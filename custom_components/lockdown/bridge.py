"""What the hub asks of Home Assistant, and what Home Assistant tells the
hub: the catalog, deliveries, presence states, phone buttons, and the
snapshot the entities show (docs/homeassistant.md).
"""

from __future__ import annotations

import logging
import re
from typing import Any

from homeassistant.config_entries import ConfigEntry
from homeassistant.const import (
    EVENT_SERVICE_REGISTERED,
    EVENT_SERVICE_REMOVED,
    EVENT_STATE_CHANGED,
)
from homeassistant.const import (
    __version__ as HA_VERSION,
)
from homeassistant.core import CALLBACK_TYPE, Event, HomeAssistant, callback
from homeassistant.exceptions import HomeAssistantError
from homeassistant.helpers.aiohttp_client import async_get_clientsession
from homeassistant.helpers.dispatcher import async_dispatcher_send
from homeassistant.helpers.event import async_call_later, async_track_state_change_event

from .client import LockdownClient
from .const import (
    ACK_PREFIX,
    CONF_TOKEN,
    CONF_URL,
    DISCONNECTED_AFTER,
    EVENT_PUSH_ACTION,
    PRESENCE_DOMAINS,
    SIGNAL_CONNECTION,
    SIGNAL_INCIDENT,
    SIGNAL_SNAPSHOT,
    VERSION,
)

_LOGGER = logging.getLogger(__name__)

# Waits this long after a service or entity appears before resending the catalog.
CATALOG_DELAY = 2


def pretty(object_id: str) -> str:
    """`mobile_app_dylans_iphone` → "Dylans iphone"."""
    return object_id.replace("mobile_app_", "", 1).replace("_", " ").capitalize()


class Bridge:
    """One per config entry."""

    def __init__(self, hass: HomeAssistant, entry: ConfigEntry) -> None:
        self.hass = hass
        self.entry = entry
        self.snapshot: dict[str, Any] | None = None
        self._watch_unsub: CALLBACK_TYPE | None = None
        self._catalog_timer: CALLBACK_TYPE | None = None
        self._online = False
        self._offline_timer: CALLBACK_TYPE | None = None
        self._unsubs: list[CALLBACK_TYPE] = []
        self.client = LockdownClient(
            async_get_clientsession(hass),
            entry.data[CONF_URL],
            entry.data[CONF_TOKEN],
            on_message=self._on_message,
            on_connect=self._on_connect,
            on_state=self._on_state,
            on_auth_failed=lambda: entry.async_start_reauth(hass),
        )

    @property
    def connected(self) -> bool:
        return self.client.connected

    @property
    def online(self) -> bool:
        """What the entities show: on from the first connection, and off only
        once the hub has been out of reach for DISCONNECTED_AFTER, so a dropped
        connection that comes back within that time never shows."""
        return self._online

    def start(self) -> None:
        bus = self.hass.bus
        self._unsubs += [
            bus.async_listen(EVENT_PUSH_ACTION, self._push_action),
            bus.async_listen(EVENT_SERVICE_REGISTERED, self._service_changed),
            bus.async_listen(EVENT_SERVICE_REMOVED, self._service_changed),
            bus.async_listen(EVENT_STATE_CHANGED, self._entity_changed, event_filter=_added_or_removed),
        ]
        self.entry.async_create_background_task(self.hass, self.client.run(), "lockdown connection")

    async def stop(self) -> None:
        for unsub in self._unsubs:
            unsub()
        self._unsubs.clear()
        if self._watch_unsub:
            self._watch_unsub()
            self._watch_unsub = None
        if self._catalog_timer:
            self._catalog_timer()
            self._catalog_timer = None
        self._cancel_offline_timer()
        await self.client.stop()

    # The catalog: what people can pick on the hub.

    def catalog(self) -> dict[str, Any]:
        names = self._phone_names()
        notify = [
            {"id": f"notify.{svc}", "name": names.get(svc, pretty(svc)), "mobile": svc.startswith("mobile_app_")}
            for svc in sorted(self.hass.services.async_services_for_domain("notify"))
            if svc not in ("notify", "send_message", "persistent_notification")
        ]
        scripts = [{"id": s.entity_id, "name": s.name} for s in self.hass.states.async_all("script")]
        entities = [{"id": s.entity_id, "name": s.name} for s in self.hass.states.async_all(PRESENCE_DOMAINS)]
        return {"type": "catalog", "notify": notify, "scripts": scripts, "entities": entities}

    def _phone_names(self) -> dict[str, str]:
        """mobile_app_<device> → the phone's own name."""
        names = {}
        for entry in self.hass.config_entries.async_entries("mobile_app"):
            device = entry.data.get("device_name")
            if device:
                slug = re.sub(r"[^a-z0-9]+", "_", device.lower()).strip("_")
                names[f"mobile_app_{slug}"] = device
        return names

    @callback
    def _service_changed(self, event: Event) -> None:
        if event.data.get("domain") in ("notify", "script"):
            self._catalog_soon()

    @callback
    def _entity_changed(self, event: Event) -> None:
        self._catalog_soon()

    @callback
    def _catalog_soon(self) -> None:
        if self._catalog_timer or not self.connected:
            return

        async def send(_now: Any) -> None:
            self._catalog_timer = None
            await self.client.send(self.catalog())

        self._catalog_timer = async_call_later(self.hass, CATALOG_DELAY, send)

    # The connection.

    async def _on_connect(self) -> None:
        await self.client.send({"type": "hello", "ha_version": HA_VERSION, "version": VERSION})
        await self.client.send(self.catalog())

    @callback
    def _on_state(self, connected: bool) -> None:
        if not connected and self._watch_unsub:
            self._watch_unsub()
            self._watch_unsub = None
        if connected:
            self._cancel_offline_timer()
            self._set_online(True)
        elif self._online and self._offline_timer is None:
            self._offline_timer = async_call_later(self.hass, DISCONNECTED_AFTER, self._gone)

    @callback
    def _gone(self, _now: Any) -> None:
        self._offline_timer = None
        self._set_online(False)

    def _cancel_offline_timer(self) -> None:
        if self._offline_timer:
            self._offline_timer()
            self._offline_timer = None

    def _set_online(self, online: bool) -> None:
        if online != self._online:
            self._online = online
            async_dispatcher_send(self.hass, SIGNAL_CONNECTION.format(self.entry.entry_id), online)

    async def _on_message(self, msg: dict[str, Any]) -> None:
        kind = msg.get("type")
        if kind == "watch":
            await self._watch(msg.get("entities") or [])
        elif kind == "call":
            self.entry.async_create_background_task(self.hass, self._call(msg), "lockdown call")
        elif kind == "snapshot":
            self.snapshot = msg
            async_dispatcher_send(self.hass, SIGNAL_SNAPSHOT.format(self.entry.entry_id))
        elif kind == "incident":
            async_dispatcher_send(self.hass, SIGNAL_INCIDENT.format(self.entry.entry_id), msg)

    async def _call(self, msg: dict[str, Any]) -> None:
        """One delivery: a notify service, or `script.turn_on`."""
        domain, _, service = str(msg.get("service", "")).partition(".")
        result: dict[str, Any] = {"type": "call_result", "id": msg.get("id"), "ok": True}
        try:
            if not self.hass.services.has_service(domain, service):
                raise HomeAssistantError(f"there's no {domain}.{service} service")
            await self.hass.services.async_call(domain, service, msg.get("data") or {}, blocking=True)
        except Exception as err:  # noqa: BLE001 - the hub logs every reason
            result = {"type": "call_result", "id": msg.get("id"), "ok": False, "error": str(err) or type(err).__name__}
        await self.client.send(result)

    async def _watch(self, entities: list[str]) -> None:
        """Sends the watched entities' states now and whenever they change."""
        if self._watch_unsub:
            self._watch_unsub()
            self._watch_unsub = None
        states = {}
        for entity_id in entities:
            state = self.hass.states.get(entity_id)
            states[entity_id] = state.state if state else "unknown"
        await self.client.send({"type": "states", "states": states})
        if not entities:
            return

        async def changed(event: Event) -> None:
            new = event.data.get("new_state")
            value = new.state if new else "unknown"
            await self.client.send({"type": "states", "states": {event.data["entity_id"]: value}})

        self._watch_unsub = async_track_state_change_event(self.hass, entities, changed)

    @callback
    def _push_action(self, event: Event) -> None:
        action = str(event.data.get("action", ""))
        if not action.startswith(ACK_PREFIX):
            return
        msg = {"type": "push_action", "action": action, "device": event.data.get("sourceDeviceID")}
        self.entry.async_create_background_task(self.hass, self.client.send(msg), "lockdown push action")


@callback
def _added_or_removed(event_data: Any) -> bool:
    """Only entities appearing or going away change the catalog."""
    if (event_data.get("old_state") is None) == (event_data.get("new_state") is None):
        return False
    domain = str(event_data.get("entity_id", "")).split(".", 1)[0]
    return domain == "script" or domain in PRESENCE_DOMAINS
