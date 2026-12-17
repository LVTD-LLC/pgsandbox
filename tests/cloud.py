"""Loopback HTTP / WebSocket double: no real account, database or credentials."""
import asyncio
import runpy
import sys
import uuid

import aiohttp
from aiohttp import web


async def test():
    run = runpy.run_path('pg-cloud')['run']
    rid = str(uuid.uuid4())
    events = []

    async def api(request):
        assert request.headers['Authorization'] == 'Bearer fixture'
        events.append(request.method)
        if request.method == 'POST':
            assert await request.json() == {'version': 17}
            return web.json_response({'id': rid, 'password': 'fixture'})
        if request.method == 'DELETE':
            assert request.path == '/sandboxes/' + rid
            return web.json_response({})
        assert request.path == f'/sandboxes/{rid}/connect'
        ws = web.WebSocketResponse()
        await ws.prepare(request)
        assert await ws.receive_bytes() == b'hello'
        await ws.send_bytes(b'world')
        await ws.close()
        return ws

    app = web.Application()
    app.router.add_route('*','/{tail:.*}',api)
    async with aiohttp.test_utils.TestServer(app) as server:
        run.__globals__['API'] = str(server.make_url('')).rstrip('/')
        async with aiohttp.ClientSession(headers={'Authorization':'Bearer fixture'}) as session:
            child = """
import os, socket
assert 'PGSANDBOX_API_KEY' not in os.environ
with socket.create_connection(('127.0.0.1', int(os.environ['PGPORT'])),timeout=5) as conn:
    conn.sendall(b'hello')
    assert conn.recv(5) == b'world'
raise SystemExit(13)
"""
            assert await run(session,{'version':17},[sys.executable,'-c',child]) == 13
            assert events == ['POST','GET','DELETE']


if __name__ == '__main__':
    import aiohttp.test_utils
    asyncio.run(test())
