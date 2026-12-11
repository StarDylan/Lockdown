"""`binary_sensor.lockdown_emergency_triggered`, `binary_sensor.lockdown_connected`,
and one `binary_sensor.lockdown_<service>` per Lockdown service, removed when
the service is deleted."""

from __future__ import annotations

from typing import Any

from homeassistant.components.binary_sensor import BinarySensorDeviceClass, BinarySensorEntity
from homeassistant.const import EntityCategory
from homeassistant.core import HomeAssistant, callback
from homeassistant.helpers import entity_registry as er
from homeassistant.helpers.dispatcher import async_dispatcher_connect
from homeassistant.helpers.entity_platform import AddConfigEntryEntitiesCallback

from . import LockdownEntry
from .const import SIGNAL_SNAPSHOT
from .entity import LockdownEntity


async def async_setup_entry(hass: HomeAssistant, entry: LockdownEntry, add: AddConfigEntryEntitiesCallback) -> None:
    add([EmergencyTriggered(entry, "emergency_triggered"), Connected(entry, "connected")])
    known: set[int] = set()

    @callback
    def new_services() -> None:
        """Adds an entity for each service the hub reports for the first time,
        and removes the entities of services it no longer reports."""
        snapshot = entry.runtime_data.snapshot
        if snapshot is None:
            return
        services = snapshot.get("services", [])
        fresh = [s for s in services if s["id"] not in known]
        known.update(s["id"] for s in fresh)
        if fresh:
            add([ServiceTriggered(entry, s["id"], s["name"]) for s in fresh])
        registry = er.async_get(hass)
        ids = {s["id"] for s in services}
        for e in er.async_entries_for_config_entry(registry, entry.entry_id):
            sid = service_id(entry.entry_id, e.unique_id)
            if sid is not None and sid not in ids:
                known.discard(sid)
                registry.async_remove(e.entity_id)

    entry.async_on_unload(async_dispatcher_connect(hass, SIGNAL_SNAPSHOT.format(entry.entry_id), new_services))
    new_services()


def service_id(entry_id: str, unique_id: str) -> int | None:
    """The service ID in a service entity's unique ID, or None for other entities."""
    prefix = f"{entry_id}_service_"
    rest = unique_id.removeprefix(prefix)
    return int(rest) if rest != unique_id and rest.isdigit() else None


class EmergencyTriggered(LockdownEntity, BinarySensorEntity):
    """On while an emergency is triggered."""

    _attr_device_class = BinarySensorDeviceClass.PROBLEM

    @property
    def is_on(self) -> bool:
        return self.snapshot.get("highest_urgency") == "emergency"


class Connected(LockdownEntity, BinarySensorEntity):
    _attr_device_class = BinarySensorDeviceClass.CONNECTIVITY
    _attr_entity_category = EntityCategory.DIAGNOSTIC

    @property
    def available(self) -> bool:
        return True

    @property
    def is_on(self) -> bool:
        return self.bridge.connected


class ServiceTriggered(LockdownEntity, BinarySensorEntity):
    """On while the service has a triggered incident."""

    _attr_device_class = BinarySensorDeviceClass.PROBLEM

    def __init__(self, entry: LockdownEntry, service_id: int, name: str) -> None:
        super().__init__(entry, f"service_{service_id}")
        self._attr_translation_key = None
        self._service_id = service_id
        self._attr_name = name

    def _service(self) -> dict[str, Any]:
        for s in self.snapshot.get("services", []):
            if s["id"] == self._service_id:
                return s
        return {}

    @property
    def is_on(self) -> bool:
        return bool(self._service().get("triggered"))

    @property
    def extra_state_attributes(self) -> dict[str, Any]:
        s = self._service()
        return {k: s.get(k) for k in ("incident", "urgency")}
