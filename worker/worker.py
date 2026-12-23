"""Private, single-node PGSandbox executor. No SQL or keys in command arguments."""
import asyncio
import contextlib
import hmac
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import ssl
import stat
import subprocess as sp
import threading
import time
import uuid

import psycopg
from aiohttp import web, WSMsgType

IMAGES = {
    13: 'f0cffcc050a9f1f3c78a9968e221badc1cdd02e2ae15b1de9b12bee1ba5ea2db',
    14: 'a54c8b1e143b22f16b0fd3e249e9297a6f08828a143ee7108b1b5ca51f352765',
    15: 'd779f60c7ab018259d986f11f14f5ab741e76f94d2d8781019d1b946bb4bd4f7',
    16: '8689d381567b857f523c0ec651a5b9143b352dc8b6c96c6823c566ba54a7458a',
    17: 'd37cf83f425854e3332fe14def56d7f1562ee512fe7b7888b9754e3b62d32a85',
    18: 'd61945156bb80d74caf2b77220d826eca2c1bc4e28fc8d9a4b3b7addd490ad3d',
}
EXTENSIONS = {'pgcrypto','uuid-ossp','hstore','citext','pg_trgm','btree_gist'}
ROOT = Path('/var/lib/pgbox')
SOCKETS = Path('/run/pgbox')
TOKEN = Path('/etc/pgbox/token').read_text().strip()
runs = {}
lock = asyncio.Lock()

def docker(*args, **kw):
    return sp.run(['docker',*args],check=True,timeout=20,stderr=sp.DEVNULL,
                  stdout=kw.pop('stdout', sp.DEVNULL),**kw)

def stop(rid):
    docker('rm','-fv','pgbox-'+rid)
    shutil.rmtree(SOCKETS/rid, ignore_errors=True)
    runs.pop(rid,None)

def cluster(rid, version, snapshot=None):
    """Only tar inside the sandbox. Never unpack tenant data on the host."""
    sock = SOCKETS/rid
    sock.mkdir(mode=0o700)
    os.chown(sock,999,999)
    name = 'pgbox-'+rid
    vol = '/var/lib/postgresql' if version==18 else '/var/lib/postgresql/data'
    docker('run','--name',name,'--label','pgbox.managed=1','--pull=never',
           '--read-only','--network=none','--cap-drop=ALL','--user=999:999',
           '--security-opt=no-new-privileges','--pids-limit=64','--memory=512m',
           '--memory-swap=512m','--cpus=1','--log-driver=none','--ipc=private',
           '--tmpfs',vol+':size=1m','--tmpfs','/tmp:size=8m,noexec',
           '--tmpfs','/work:size=320m,uid=999,gid=999,mode=0700,noexec',
           '-v',str(sock)+':/sock','-d','--entrypoint=sleep',
           'postgres@sha256:'+IMAGES[version],'10900')
    def execute(*args,**kw):
        docker('exec','-i',name,*args,**kw)
    if snapshot:
        with snapshot.open('rb') as src:
            execute('tar','-C','/work','-xf','-',stdin=src)
    else:
        execute('initdb','-D','/work/db','--auth-local=peer','--auth-host=reject',
                '--locale=C.UTF-8','--encoding=UTF8','--no-sync')
        execute('sh','-c','cat > /work/db/pg_hba.conf',input=b'local all postgres peer\nlocal postgres tester scram-sha-256\n')
    execute('pg_ctl','-D','/work/db','-l','/dev/null','-w','-t','8','-o',
            # PostgreSQL 13 still defaults to md5 passwords; pg_hba only accepts SCRAM.
            "-k /sock -c listen_addresses='' -c password_encryption=scram-sha-256 -c shared_buffers=16MB -c max_connections=20 "
            "-c jit=off -c temp_file_limit=32768 -c log_statement=none",'start')
    return execute

def create(owner, data, build):
    name = data.get('name' if build else 'template')
    if name is not None and (not isinstance(name,str) or not re.fullmatch('[a-z][a-z0-9_-]{0,47}',name)):
        raise web.HTTPBadRequest()
    directory = ROOT/owner
    directory.mkdir(exist_ok=True)
    path = directory/name if name else None
    version = data.get("version") if data.get("version") is not None else 16
    extensions = data.get('extensions') or []
    ttl = data.get('ttl_seconds',10800)
    if type(ttl)!=int or not 1<=ttl<=10800 or version not in IMAGES or not set(extensions)<=EXTENSIONS:
        raise web.HTTPBadRequest()
    if build:
        if not path:
            raise web.HTTPBadRequest()
        if path.exists():
            raise web.HTTPConflict()
        if len(list(directory.glob('*')))>=5 or len(list(ROOT.glob('*/*')))>=48:
            raise web.HTTPTooManyRequests()
    elif path:
        if not path.exists():
            raise web.HTTPNotFound()
        if data.get('version') or extensions:
            raise web.HTTPBadRequest()
        version=int(next(path.iterdir()).name)
    if len(runs)>=10 or sum(r['owner']==owner for r in runs.values())>=3:
        raise web.HTTPTooManyRequests()
    rid=str(uuid.uuid4())
    password=secrets.token_hex(24)
    watchdog=threading.Timer(40,lambda: docker("kill","pgbox-"+rid))
    watchdog.start()
    try:
        execute=cluster(rid,version,path/str(version) if path and not build else None)
        sql=("ALTER ROLE" if path and not build else "CREATE ROLE")+f" tester LOGIN PASSWORD '{password}';"
        if build or not path:
            sql+="GRANT CREATE ON DATABASE postgres TO tester; GRANT CREATE ON SCHEMA public TO tester;"
            sql+=''.join(f'CREATE EXTENSION "{ext}";' for ext in set(extensions))
        execute('psql','-X','-h','/sock','-v','ON_ERROR_STOP=1',input=sql.encode())
        if build:
            # libpq, not psql: backslash commands and client filesystem access are never interpreted.
            with psycopg.connect(host=str(SOCKETS/rid),user='tester',password=password,
                                 dbname='postgres',options='-c statement_timeout=12000') as db:
                if data.get('sql'):
                    db.execute(data['sql'])
            execute('pg_ctl','-D','/work/db','-w','-m','fast','stop')
            tmp=directory/('.'+rid)
            tmp.mkdir()
            try:
                with (tmp/str(version)).open('wb') as dst:
                    execute('tar','-C','/work','-cf','-','db',stdout=dst)
                tmp.rename(path)
            finally:
                shutil.rmtree(tmp,ignore_errors=True)
            return dict(name=name,version=version)
        runs[rid]=dict(owner=owner,id=rid,version=version,expires_at=int(time.time())+ttl)
        return dict(id=rid,version=version,expires_at=runs[rid]['expires_at'],password=password,
                    user='tester',database='postgres',connect_path=f'/api/v1/sandboxes/{rid}/connect')
    except psycopg.Error:
        raise web.HTTPUnprocessableEntity() from None
    finally:
        watchdog.cancel()
        if rid not in runs:
            with contextlib.suppress(sp.CalledProcessError):
                stop(rid)

def manage(owner,kind,key,method,data):
    if method=='POST' and not key:
        return create(owner,data,kind=='templates')
    if method=='GET' and not key:
        if kind=='templates':
            return dict(templates=[dict(name=p.name,version=int(next(p.iterdir()).name))
                                   for p in (ROOT/owner).glob('[a-z]*')])
        return dict(sandboxes=[dict(id=k,version=v['version'],expires_at=v['expires_at'])
                               for k,v in runs.copy().items() if v['owner']==owner])
    if method=='DELETE' and key:
        if kind=='templates' and re.fullmatch('[a-z][a-z0-9_-]{0,47}',key) and (ROOT/owner/key).exists():
            shutil.rmtree(ROOT/owner/key)
        elif kind=='sandboxes' and runs.get(key,{}).get('owner')==owner:
            stop(key)
        else:
            raise web.HTTPNotFound()
        return dict(deleted=True)
    raise web.HTTPBadRequest()

async def relay(request,owner,key):
    run=runs.get(key)
    if not run or run['owner']!=owner or run['expires_at']<=time.time():
        raise web.HTTPNotFound()
    sock=SOCKETS/key/'.s.PGSQL.5432'
    if not stat.S_ISSOCK(sock.lstat().st_mode):
        raise web.HTTPNotFound()
    reader,writer=await asyncio.open_unix_connection(str(sock))
    ws=web.WebSocketResponse(compress=False,max_msg_size=131072)
    async def upload():
        async for message in ws:
            if message.type!=WSMsgType.BINARY:
                break
            writer.write(message.data)
            await writer.drain()
    async def download():
        while chunk:=await reader.read(65536):
            await ws.send_bytes(chunk)
    try:
        await ws.prepare(request)
        tasks=[asyncio.create_task(f()) for f in (upload,download)]
        try:
            await asyncio.wait(tasks,return_when=asyncio.FIRST_COMPLETED,timeout=max(0,run['expires_at']-time.time()))
        finally:
            for task in tasks:
                task.cancel()
            await asyncio.gather(*tasks,return_exceptions=True)
            await ws.close()
    finally:
        writer.close()
    return ws

async def handle(request):
    if not hmac.compare_digest(request.headers.get('Authorization',''),'Bearer '+TOKEN):
        raise web.HTTPUnauthorized()
    owner,kind,key,*extra=request.path.strip('/').split('/')+['']
    if str(uuid.UUID(owner))!=owner or kind not in ('templates','sandboxes'):
        raise web.HTTPBadRequest()
    if extra==['connect',''] and kind=='sandboxes':
        return await relay(request,owner,key)
    data=await request.json() if request.method=='POST' else {}
    try:
        await asyncio.wait_for(lock.acquire(),timeout=8)
    except TimeoutError:
        raise web.HTTPTooManyRequests() from None
    try:
        result=await asyncio.to_thread(manage,owner,kind,key,request.method,data)
    finally:
        lock.release()
    return web.json_response(result)

async def reap():
    while True:
        await asyncio.sleep(1)
        for key,r in runs.copy().items():
            if r['expires_at']<=time.time():
                with contextlib.suppress(sp.SubprocessError):
                    await asyncio.to_thread(stop,key)

async def startup(app):
    for name in docker('ps','-a','--filter','label=pgbox.managed=1','--format','{{.Names}}',stdout=sp.PIPE).stdout.decode().split():
        if re.fullmatch('pgbox-[a-f0-9-]{36}',name):
            stop(name[6:])
    app['reaper']=asyncio.create_task(reap())

if __name__=='__main__':
    ctx=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    ctx.load_cert_chain('worker.crt','worker.key')
    app=web.Application()
    app.on_startup.append(startup)
    app.router.add_route('*','/{tail:.*}',handle)
    web.run_app(app,host='10.10.10.30',port=8443,ssl_context=ctx,access_log=None)
