"""Integration against a dedicated worker with disposable test tenants."""
import asyncio, os, uuid, ssl, aiohttp, psycopg

async def main():
    a,b = str(uuid.uuid4()),str(uuid.uuid4())
    ctx = ssl.create_default_context(cafile='worker.crt')
    async with aiohttp.ClientSession(headers={'Authorization':'Bearer '+os.environ['WORKER_TOKEN']}, connector=aiohttp.TCPConnector(ssl=ctx)) as s:
        async def call(method,path,body=None,owner=a,status=200):
            async with s.request(method,'https://10.10.10.30:8443/'+owner+path,json=body) as r:
                assert r.status==status,(r.status,await r.text())
                return await r.json() if status==200 else None
        await call('POST','/templates',{'name':'bad','sql':'CREATE ROLE x SUPERUSER'},status=422)
        await call('POST','/templates',{'name':'orders','sql':'create table orders(id int); insert into orders values(42)','extensions':['pgcrypto']})
        await call('POST','/sandboxes',{'template':'orders'},owner=b,status=404)
        one,two=[await call('POST','/sandboxes',{'template':'orders'}) for _ in range(2)]
        await call('DELETE','/sandboxes/'+one['id'],owner=b,status=404)
        for run in (one,two):
            with psycopg.connect(host='/run/pgbox/'+run['id'],user='tester',password=run['password'],dbname='postgres') as db:
                assert db.execute('show is_superuser').fetchone()[0]=='off'
                assert db.execute('select * from orders').fetchone()[0]==42
                db.execute('truncate orders')
            await call('DELETE','/sandboxes/'+run['id'])
        await call('DELETE','/templates/orders')
        # Every supported major starts empty and from a template, and authenticates with SCRAM.
        for version in (13,14,15,16,17,18):
            name='v'+str(version)
            await call('POST','/templates',{'name':name,'version':version,'sql':'create table t(id int); insert into t values(7)','extensions':['citext']})
            for body in ({'version':version},{'template':name}):
                run=await call('POST','/sandboxes',body)
                assert run['version']==version,run
                with psycopg.connect(host='/run/pgbox/'+run['id'],user='tester',password=run['password'],dbname='postgres') as db:
                    assert db.execute('show server_version_num').fetchone()[0].startswith(str(version)),version
                    assert db.execute('show password_encryption').fetchone()[0]=='scram-sha-256'
                    if 'template' in body:
                        assert db.execute('select id from t').fetchone()[0]==7
                await call('DELETE','/sandboxes/'+run['id'])
            await call('DELETE','/templates/'+name)
        await call('POST','/sandboxes',{'version':12},status=400)
        assert (await call('GET','/sandboxes'))['sandboxes']==[]
        print('isolation, privileges, templates, versions 13-18, cleanup passed')
asyncio.run(main())
