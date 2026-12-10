"""Setting Lockdown up: the connection token is swapped for a long-lived one."""

import asyncio

from homeassistant.data_entry_flow import FlowResultType

from custom_components.lockdown.const import DOMAIN
from homeassistant import config_entries

from .conftest import LONG_TOKEN, SETUP_TOKEN


async def start(hass):
    return await hass.config_entries.flow.async_init(DOMAIN, context={"source": config_entries.SOURCE_USER})


async def test_the_token_is_swapped_and_saved(hass, hub):
    flow = await start(hass)
    assert flow["type"] is FlowResultType.FORM
    result = await hass.config_entries.flow.async_configure(
        flow["flow_id"], {"url": hub.url + "/", "token": SETUP_TOKEN}
    )
    assert result["type"] is FlowResultType.CREATE_ENTRY
    assert result["data"] == {"url": hub.url, "token": LONG_TOKEN}
    await hass.async_block_till_done()
    await hub.wait_for("hello")
    entry = hass.config_entries.async_entries(DOMAIN)[0]
    await hass.config_entries.async_unload(entry.entry_id)


async def test_a_wrong_token_or_address_says_so(hass, hub):
    flow = await start(hass)
    result = await hass.config_entries.flow.async_configure(flow["flow_id"], {"url": hub.url, "token": "nope"})
    assert result["errors"] == {"token": "invalid_token"}
    result = await hass.config_entries.flow.async_configure(
        flow["flow_id"], {"url": "http://127.0.0.1:1", "token": SETUP_TOKEN}
    )
    assert result["errors"] == {"url": "cannot_connect"}


async def test_only_one_hub(hass, entry):
    flow = await start(hass)
    assert flow["type"] is FlowResultType.ABORT


async def test_a_refused_token_asks_to_reconnect(hass, hub, entry):
    hub.token = "something else"
    await hub.close()
    for _ in range(300):
        await hass.async_block_till_done()
        if hass.config_entries.flow.async_progress():
            break
        await asyncio.sleep(0.02)
    flows = hass.config_entries.flow.async_progress()
    assert [f["context"]["source"] for f in flows] == ["reauth"]
    result = await hass.config_entries.flow.async_configure(flows[0]["flow_id"], {"token": SETUP_TOKEN})
    assert result["type"] is FlowResultType.ABORT
    assert result["reason"] == "reauth_successful"
