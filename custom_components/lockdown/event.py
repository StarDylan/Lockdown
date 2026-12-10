"""`event.lockdown_incident`: fires when an incident is triggered,
acknowledged, escalated or resolved."""

from __future__ import annotations

from typing import Any

from homeassistant.components.event import EventEntity
from homeassistant.core import HomeAssistant, callback
from homeassistant.helpers.dispatcher import async_dispatcher_connect
from homeassistant.helpers.entity_platform import AddConfigEntryEntitiesCallback

from . import LockdownEntry
from .const import EVENT_TYPES, SIGNAL_INCIDENT
from .entity import LockdownEntity

FIELDS = ("number", "title", "service", "status", "urgency", "priority", "drill", "url")


async def async_setup_entry(hass: HomeAssistant, entry: LockdownEntry, add: AddConfigEntryEntitiesCallback) -> None:
    add([IncidentEvent(entry, "incident")])


class IncidentEvent(LockdownEntity, EventEntity):
    _attr_event_types = EVENT_TYPES
    _attr_icon = "mdi:alarm-light-outline"

    @property
    def available(self) -> bool:
        return self.bridge.connected

    async def async_added_to_hass(self) -> None:
        await super().async_added_to_hass()
        self.async_on_remove(
            async_dispatcher_connect(self.hass, SIGNAL_INCIDENT.format(self._entry.entry_id), self._incident)
        )

    @callback
    def _incident(self, msg: dict[str, Any]) -> None:
        if msg.get("event") not in EVENT_TYPES:
            return
        self._trigger_event(msg["event"], {k: msg.get(k) for k in FIELDS})
        self.async_write_ha_state()
