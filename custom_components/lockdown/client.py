"""The one WebSocket to the Lockdown hub (docs/homeassistant.md,
"Connection"). Home Assistant always starts it and reconnects with backoff.
"""

from __future__ import annotations

import asyncio
import itertools
import logging
from collections.abc import Awaitable, Callable
from typing import Any

import aiohttp

from .const import (
    ACTION_TIMEOUT,
    BACKOFF_FIRST,
    BACKOFF_MAX,
    PING_EVERY,
)

_LOGGER = logging.getLogger(__name__)

Handler = Callable[[dict[str, Any]], Awaitable[None]]


class AuthFailed(Exception):
    """The hub refused the token: Home Assistant has to be connected again."""


class HubError(Exception):
    """The hub answered an action with an error, in plain language."""


class LockdownClient:
    """Keeps the WebSocket open and passes each message to `on_message`."""

    def __init__(
        self,
        session: aiohttp.ClientSession,
        url: str,
        token: str,
        on_message: Handler,
        on_connect: Callable[[], Awaitable[None]],
        on_state: Callable[[bool], None],
        on_auth_failed: Callable[[], None],
    ) -> None:
        self._session = session
        self._url = url.rstrip("/") + "/api/v2/ha/ws"
        self._token = token
        self._on_message = on_message
        self._on_connect = on_connect
        self._on_state = on_state
        self._on_auth_failed = on_auth_failed
        self._ws: aiohttp.ClientWebSocketResponse | None = None
        self._ids = itertools.count(1)
        self._waiting: dict[int, asyncio.Future[dict[str, Any]]] = {}
        self._stopped = False

    @property
    def connected(self) -> bool:
        return self._ws is not None and not self._ws.closed

    async def run(self) -> None:
        """Connects, and reconnects after any failure, until stopped."""
        backoff = BACKOFF_FIRST
        while not self._stopped:
            try:
                await self._session_once()
                backoff = BACKOFF_FIRST
            except AuthFailed:
                _LOGGER.warning("The Lockdown hub refused the token; reconfigure the integration")
                self._on_auth_failed()
                return
            except (TimeoutError, aiohttp.ClientError, OSError) as err:
                _LOGGER.debug("Lockdown connection failed: %s", err)
            if self._stopped:
                return
            await asyncio.sleep(backoff)
            backoff = min(backoff * 2, BACKOFF_MAX)

    async def _session_once(self) -> None:
        headers = {"Authorization": f"Bearer {self._token}"}
        try:
            ws = await self._session.ws_connect(
                self._url, headers=headers, timeout=aiohttp.ClientWSTimeout(ws_receive=PING_EVERY * 3, ws_close=10)
            )
        except aiohttp.WSServerHandshakeError as err:
            if err.status in (401, 403):
                raise AuthFailed from err
            raise
        self._ws = ws
        self._on_state(True)
        pinger = asyncio.create_task(self._ping())
        try:
            await self._on_connect()
            async for msg in ws:
                if msg.type != aiohttp.WSMsgType.TEXT:
                    continue
                try:
                    data = msg.json()
                except ValueError:
                    _LOGGER.warning("Lockdown sent something unreadable")
                    continue
                await self._dispatch(data)
        finally:
            pinger.cancel()
            self._ws = None
            for fut in self._waiting.values():
                if not fut.done():
                    fut.set_exception(HubError("the hub disconnected"))
            self._waiting.clear()
            self._on_state(False)
            if not ws.closed:
                await ws.close()

    async def _dispatch(self, data: dict[str, Any]) -> None:
        kind = data.get("type")
        if kind == "action_result":
            fut = self._waiting.pop(data.get("id"), None)
            if fut is not None and not fut.done():
                fut.set_result(data)
            return
        if kind == "ping":
            await self.send({"type": "pong"})
            return
        if kind == "pong":
            return
        try:
            await self._on_message(data)
        except Exception:  # noqa: BLE001 - one bad message mustn't drop the link
            _LOGGER.exception("Handling a Lockdown %s message failed", kind)

    async def _ping(self) -> None:
        while True:
            await asyncio.sleep(PING_EVERY)
            await self.send({"type": "ping"})

    async def send(self, message: dict[str, Any]) -> bool:
        """Sends if connected."""
        ws = self._ws
        if ws is None or ws.closed:
            return False
        try:
            await ws.send_json(message)
        except (aiohttp.ClientError, ConnectionError):
            return False
        return True

    async def action(self, data: dict[str, Any]) -> dict[str, Any]:
        """Runs a `lockdown.*` action on the hub and returns its answer."""
        if not self.connected:
            raise HubError("Home Assistant isn't connected to the Lockdown hub")
        msg_id = next(self._ids)
        fut: asyncio.Future[dict[str, Any]] = asyncio.get_running_loop().create_future()
        self._waiting[msg_id] = fut
        await self.send({"type": "action", "id": msg_id, "data": data})
        try:
            result = await asyncio.wait_for(fut, ACTION_TIMEOUT)
        except TimeoutError as err:
            raise HubError(f"the hub didn't answer within {ACTION_TIMEOUT} seconds") from err
        finally:
            self._waiting.pop(msg_id, None)
        if not result.get("ok"):
            raise HubError(result.get("error") or "the hub refused it")
        return result.get("answer") or {}

    async def stop(self) -> None:
        self._stopped = True
        if self._ws is not None:
            await self._ws.close()
