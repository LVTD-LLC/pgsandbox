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
        # Run SQL over HTTP, save a migrated database as a template, and start a copy of it.
        run=await call('POST','/sandboxes',{'version':17,'label':'pr-12 owner/repo'})
        assert (await call('GET','/sandboxes/'+run['id']))['label']=='pr-12 owner/repo'
        await call('GET','/sandboxes/'+run['id'],owner=b,status=404)
        await call('POST','/sandboxes/'+run['id']+'/sql',{'sql':'select 1'},owner=b,status=404)
        out=await call('POST','/sandboxes/'+run['id']+'/sql',{'sql':'create table kept(id int, note text); insert into kept values (1,null),(2,$$two$$); select * from kept order by id'})
        assert out['columns']==['id','note'] and out['rows']==[['1',None],['2','two']] and not out['truncated'],out
        out=await call('POST','/sandboxes/'+run['id']+'/sql',{'sql':'select g from generate_series(1,1500) g'})
        assert len(out['rows'])==1000 and out['truncated'],out
        async with s.post('https://10.10.10.30:8443/'+a+'/sandboxes/'+run['id']+'/sql',json={'sql':'select * from missing'}) as r:
            failure=await r.json()
            assert r.status==422 and failure['sqlstate']=='42P01' and 'missing' in failure['error'],failure
        await call('POST','/sandboxes/'+run['id']+'/sql',{'sql':'create database scratch'})
        with psycopg.connect(host='/run/pgbox/'+run['id'],user='tester',password=run['password'],dbname='scratch') as db:
            assert db.execute('select current_database()').fetchone()[0]=='scratch'
        await call('POST','/sandboxes/'+run['id']+'/snapshot',{'name':'Bad'},status=400)
        await call('POST','/sandboxes/'+run['id']+'/snapshot',{'name':'saved'},owner=b,status=404)
        for _ in range(2):  # the second save replaces the first
            assert (await call('POST','/sandboxes/'+run['id']+'/snapshot',{'name':'saved'}))=={'name':'saved','version':17}
        assert (await call('POST','/sandboxes/'+run['id']+'/sql',{'sql':'select count(*) from kept'}))['rows']==[['2']]
        copy=await call('POST','/sandboxes',{'template':'saved'})
        assert copy['version']==17 and copy['template']=='saved',copy
        assert (await call('POST','/sandboxes/'+copy['id']+'/sql',{'sql':'select note from kept where id=2'}))['rows']==[['two']]
        assert [t['name'] for t in (await call('GET','/templates'))['templates']]==['saved']
        for item in (run,copy):
            await call('DELETE','/sandboxes/'+item['id'])
        await call('DELETE','/templates/saved')
        assert (await call('GET','/sandboxes'))['sandboxes']==[]
        print('isolation, privileges, templates, versions 13-18, sql, snapshots, cleanup passed')
asyncio.run(main())
