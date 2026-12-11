"""A fake Lockdown hub for the integration's tests: it swaps connection
tokens and speaks the WebSocket protocol in docs/homeassistant.md."""

from __future__ import annotations

import asyncio
from typing import Any

import pytest
from aiohttp import WSMsgType, web
from aiohttp.test_utils import TestServer
from pytest_homeassistant_custom_component.common import MockConfigEntry

from custom_components.lockdown.const import DOMAIN

SETUP_TOKEN = "ldha_setup_ok"
LONG_TOKEN = "ldha_long"


class FakeHub:
    def __init__(self) -> None:
        self.received: list[dict[str, Any]] = []
        self.ws: web.WebSocketResponse | None = None
        self.token = LONG_TOKEN
        # Answers actions: data → (ok, answer or error).
        self.answer = lambda data: (True, {"ok": True, "incident": 7, "result": "created"})
        self.server: TestServer | None = None
        # While down, connections are turned away as if the hub were unreachable.
        self.down = False

    @property
    def url(self) -> str:
        assert self.server is not None
        return str(self.server.make_url("")).rstrip("/")

    async def connect(self, request: web.Request) -> web.Response:
        body = await request.json()
        if body.get("token") != SETUP_TOKEN:
            return web.json_response({"ok": False, "error": "wrong token"}, status=401)
        return web.json_response({"ok": True, "token": LONG_TOKEN, "hub": "0.3.0"})

    async def socket(self, request: web.Request) -> web.StreamResponse:
        if self.down:
            return web.Response(status=503)
        if request.headers.get("Authorization") != f"Bearer {self.token}":
            return web.json_response({"ok": False}, status=401)
        ws = web.WebSocketResponse()
        await ws.prepare(request)
        self.ws = ws
        async for msg in ws:
            if msg.type != WSMsgType.TEXT:
                continue
            data = msg.json()
            self.received.append(data)
            if data.get("type") == "action":
                ok, answer = self.answer(data["data"])
                reply = {"type": "action_result", "id": data["id"], "ok": ok}
                reply.update({"answer": answer} if ok else {"error": answer})
                await ws.send_json(reply)
        self.ws = None
        return ws

    async def send(self, message: dict[str, Any]) -> None:
        assert self.ws is not None, "Home Assistant isn't connected"
        await self.ws.send_json(message)

    async def wait_for(self, kind: str, match=lambda m: True, timeout: float = 3) -> dict[str, Any]:
        """The first message of this type (and matching), waiting for it."""
        async with asyncio.timeout(timeout):
            while True:
                for m in self.received:
                    if m.get("type") == kind and match(m):
                        return m
                await asyncio.sleep(0.01)

    async def close(self) -> None:
        if self.ws is not None:
            await self.ws.close()


@pytest.fixture(autouse=True)
def auto_enable_custom_integrations(enable_custom_integrations):
    yield


@pytest.fixture
async def hub(socket_enabled) -> FakeHub:
    fake = FakeHub()
    app = web.Application()
    app.router.add_post("/api/v2/ha/connect", fake.connect)
    app.router.add_get("/api/v2/ha/ws", fake.socket)
    fake.server = TestServer(app, host="127.0.0.1")
    await fake.server.start_server()
    yield fake
    await fake.close()
    await fake.server.close()


@pytest.fixture
async def entry(hass, hub: FakeHub) -> MockConfigEntry:
    """Lockdown set up and connected to the fake hub."""
    e = MockConfigEntry(domain=DOMAIN, unique_id=DOMAIN, title="Lockdown", data={"url": hub.url, "token": LONG_TOKEN})
    e.add_to_hass(hass)
    assert await hass.config_entries.async_setup(e.entry_id)
    await hass.async_block_till_done()
    await hub.wait_for("catalog")
    yield e
    await hass.config_entries.async_unload(e.entry_id)
    await hass.async_block_till_done()
