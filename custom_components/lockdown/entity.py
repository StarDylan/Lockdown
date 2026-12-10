"""What every Lockdown entity shares: the Lockdown device, and updating
from the hub's latest snapshot (docs/v2/homeassistant.md, "Entities")."""

from __future__ import annotations

from typing import Any

from homeassistant.config_entries import ConfigEntry
from homeassistant.core import callback
from homeassistant.helpers.device_registry import DeviceInfo
from homeassistant.helpers.dispatcher import async_dispatcher_connect
from homeassistant.helpers.entity import Entity

from .bridge import Bridge
from .const import CONF_URL, DOMAIN, SIGNAL_CONNECTION, SIGNAL_SNAPSHOT, VERSION


class LockdownEntity(Entity):
    _attr_has_entity_name = True
    _attr_should_poll = False

    def __init__(self, entry: ConfigEntry, key: str) -> None:
        self._entry = entry
        self._attr_unique_id = f"{entry.entry_id}_{key}"
        self._attr_translation_key = key
        self._attr_device_info = DeviceInfo(
            identifiers={(DOMAIN, entry.entry_id)},
            name="Lockdown",
            manufacturer="Lockdown",
            sw_version=VERSION,
            configuration_url=entry.data[CONF_URL],
        )

    @property
    def bridge(self) -> Bridge:
        return self._entry.runtime_data

    @property
    def snapshot(self) -> dict[str, Any]:
        return self.bridge.snapshot or {}

    @property
    def available(self) -> bool:
        return self.bridge.connected and self.bridge.snapshot is not None

    async def async_added_to_hass(self) -> None:
        for signal in (SIGNAL_SNAPSHOT, SIGNAL_CONNECTION):
            self.async_on_remove(
                async_dispatcher_connect(self.hass, signal.format(self._entry.entry_id), self._updated)
            )

    @callback
    def _updated(self, *_args: Any) -> None:
        self.async_write_ha_state()
