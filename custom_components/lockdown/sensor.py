"""`sensor.lockdown_open_incidents` and `sensor.lockdown_highest_urgency`."""

from __future__ import annotations

from typing import Any

from homeassistant.components.sensor import SensorDeviceClass, SensorEntity
from homeassistant.core import HomeAssistant
from homeassistant.helpers.entity_platform import AddConfigEntryEntitiesCallback

from . import LockdownEntry
from .entity import LockdownEntity


async def async_setup_entry(hass: HomeAssistant, entry: LockdownEntry, add: AddConfigEntryEntitiesCallback) -> None:
    add([OpenIncidents(entry, "open_incidents"), HighestUrgency(entry, "highest_urgency")])


class OpenIncidents(LockdownEntity, SensorEntity):
    _attr_icon = "mdi:alarm-light"
    _attr_native_unit_of_measurement = "incidents"

    @property
    def native_value(self) -> int:
        return int(self.snapshot.get("open", 0))

    @property
    def extra_state_attributes(self) -> dict[str, Any]:
        s = self.snapshot
        return {
            "triggered": s.get("triggered", 0),
            "acknowledged": s.get("acknowledged", 0),
            "incidents": s.get("incidents", []),
        }


class HighestUrgency(LockdownEntity, SensorEntity):
    _attr_device_class = SensorDeviceClass.ENUM
    _attr_options = ["none", "low", "urgent", "emergency"]
    _attr_icon = "mdi:alert"

    @property
    def native_value(self) -> str:
        return str(self.snapshot.get("highest_urgency", "none"))

    @property
    def extra_state_attributes(self) -> dict[str, Any]:
        return {"incident": self.snapshot.get("worst")}
