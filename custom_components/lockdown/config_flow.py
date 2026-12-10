"""Setting Lockdown up in Home Assistant's UI: the hub's address and the
one-time connection token from the hub's Integrations page, swapped for a
long-lived token (docs/v2/homeassistant.md, "Setup").
"""

from __future__ import annotations

import asyncio
from collections.abc import Mapping
from typing import Any

import aiohttp
import voluptuous as vol
from homeassistant.config_entries import ConfigFlow, ConfigFlowResult
from homeassistant.helpers.aiohttp_client import async_get_clientsession

from .const import CONF_TOKEN, CONF_URL, DOMAIN


class CannotConnect(Exception):
    """The hub couldn't be reached."""


class BadToken(Exception):
    """The hub refused the connection token."""


async def swap_token(session: aiohttp.ClientSession, url: str, token: str) -> str:
    """Trades a connection token for the long-lived one."""
    try:
        async with asyncio.timeout(10):
            resp = await session.post(f"{url}/api/v2/ha/connect", json={"token": token.strip()})
            body = await resp.json(content_type=None)
    except (TimeoutError, aiohttp.ClientError, ValueError) as err:
        raise CannotConnect from err
    if resp.status in (401, 403):
        raise BadToken
    if resp.status != 200 or not isinstance(body, dict) or not body.get("token"):
        raise CannotConnect
    return str(body["token"])


class LockdownConfigFlow(ConfigFlow, domain=DOMAIN):
    VERSION = 1

    async def _try(self, url: str, token: str) -> tuple[str | None, dict[str, str]]:
        try:
            return await swap_token(async_get_clientsession(self.hass), url, token), {}
        except BadToken:
            return None, {CONF_TOKEN: "invalid_token"}
        except CannotConnect:
            return None, {CONF_URL: "cannot_connect"}

    async def async_step_user(self, user_input: dict[str, Any] | None = None) -> ConfigFlowResult:
        await self.async_set_unique_id(DOMAIN)
        self._abort_if_unique_id_configured()
        errors: dict[str, str] = {}
        url = "http://lockdown-hub:8080"
        if user_input is not None:
            url = user_input[CONF_URL].strip().rstrip("/")
            long_token, errors = await self._try(url, user_input[CONF_TOKEN])
            if long_token:
                return self.async_create_entry(title="Lockdown", data={CONF_URL: url, CONF_TOKEN: long_token})
        schema = vol.Schema({vol.Required(CONF_URL, default=url): str, vol.Required(CONF_TOKEN): str})
        return self.async_show_form(step_id="user", data_schema=schema, errors=errors)

    async def async_step_reauth(self, entry_data: Mapping[str, Any]) -> ConfigFlowResult:
        return await self.async_step_reauth_confirm()

    async def async_step_reauth_confirm(self, user_input: dict[str, Any] | None = None) -> ConfigFlowResult:
        entry = self._get_reauth_entry()
        errors: dict[str, str] = {}
        if user_input is not None:
            long_token, errors = await self._try(entry.data[CONF_URL], user_input[CONF_TOKEN])
            if long_token:
                return self.async_update_reload_and_abort(entry, data_updates={CONF_TOKEN: long_token})
        return self.async_show_form(
            step_id="reauth_confirm",
            data_schema=vol.Schema({vol.Required(CONF_TOKEN): str}),
            errors=errors,
            description_placeholders={"url": entry.data[CONF_URL]},
        )
