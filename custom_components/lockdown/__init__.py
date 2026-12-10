"""Lockdown for Home Assistant (docs/v2/homeassistant.md).

Connects to a Lockdown hub so its people can be notified through Home
Assistant, automations can trigger, acknowledge and resolve incidents, and
Lockdown's state shows up as entities.
"""

from __future__ import annotations

from typing import Any

import voluptuous as vol
from homeassistant.config_entries import ConfigEntry
from homeassistant.const import Platform
from homeassistant.core import HomeAssistant, ServiceCall, ServiceResponse, SupportsResponse
from homeassistant.exceptions import HomeAssistantError
from homeassistant.helpers import config_validation as cv
from homeassistant.helpers.typing import ConfigType

from .bridge import Bridge
from .client import HubError
from .const import DOMAIN

PLATFORMS = [Platform.BINARY_SENSOR, Platform.EVENT, Platform.SENSOR]

type LockdownEntry = ConfigEntry[Bridge]

CONFIG_SCHEMA = cv.config_entry_only_config_schema(DOMAIN)

_SERVICE = vol.Any(cv.string, cv.positive_int)
_FIELDS = {
    vol.Optional("dedup"): cv.string,
    vol.Optional("urgency"): vol.In(["high", "low"]),
    vol.Optional("priority"): vol.In(["P1", "P2", "P3", "P4", "P5"]),
    vol.Optional("severity"): vol.In(["critical", "error", "warning", "info"]),
    vol.Optional("details"): vol.Any(dict, cv.string),
    vol.Optional("links"): list,
    vol.Optional("source"): cv.string,
}
TRIGGER_SCHEMA = vol.Schema({vol.Required("service"): _SERVICE, vol.Required("title"): cv.string, **_FIELDS})
CLOSE_SCHEMA = vol.All(
    vol.Schema(
        {
            vol.Optional("service"): _SERVICE,
            vol.Optional("dedup"): cv.string,
            vol.Optional("incident"): vol.Any(cv.positive_int, cv.string),
        }
    ),
    cv.has_at_least_one_key("incident", "dedup"),
)


async def async_setup(hass: HomeAssistant, config: ConfigType) -> bool:
    """Registers `lockdown.trigger`, `lockdown.acknowledge` and `lockdown.resolve`."""

    async def run(call: ServiceCall) -> ServiceResponse:
        entries = hass.config_entries.async_loaded_entries(DOMAIN)
        if not entries:
            raise HomeAssistantError("Lockdown isn't set up")
        bridge: Bridge = entries[0].runtime_data
        data: dict[str, Any] = {"action": call.service, **call.data}
        if call.service != "trigger" and "incident" not in data and "service" not in data:
            raise HomeAssistantError("Give service and dedup, or incident")
        automation = _automation_name(hass, call)
        if automation and call.service == "trigger":
            data.setdefault("context", automation)
        try:
            answer = await bridge.client.action(data)
        except HubError as err:
            raise HomeAssistantError(f"Lockdown: {err}") from err
        return answer if call.return_response else None

    for name, schema in (("trigger", TRIGGER_SCHEMA), ("acknowledge", CLOSE_SCHEMA), ("resolve", CLOSE_SCHEMA)):
        hass.services.async_register(DOMAIN, name, run, schema=schema, supports_response=SupportsResponse.OPTIONAL)
    return True


def _automation_name(hass: HomeAssistant, call: ServiceCall) -> str | None:
    """The automation that made this call, so the hub's timeline can name it."""
    for state in hass.states.async_all("automation"):
        if state.context.id in (call.context.id, call.context.parent_id):
            return state.name
    return None


async def async_setup_entry(hass: HomeAssistant, entry: LockdownEntry) -> bool:
    bridge = Bridge(hass, entry)
    entry.runtime_data = bridge
    await hass.config_entries.async_forward_entry_setups(entry, PLATFORMS)
    bridge.start()
    return True


async def async_unload_entry(hass: HomeAssistant, entry: LockdownEntry) -> bool:
    ok = await hass.config_entries.async_unload_platforms(entry, PLATFORMS)
    await entry.runtime_data.stop()
    return ok
