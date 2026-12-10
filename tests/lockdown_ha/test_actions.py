"""`lockdown.trigger`, `lockdown.acknowledge` and `lockdown.resolve`."""

import pytest
from homeassistant.exceptions import HomeAssistantError
from homeassistant.setup import async_setup_component

from custom_components.lockdown.const import DOMAIN


async def test_trigger_sends_the_fields_and_returns_the_answer(hass, hub, entry):
    answer = await hass.services.async_call(
        DOMAIN,
        "trigger",
        {"service": "Appliances", "title": "Freezer above -10 °F", "severity": "critical", "dedup": "freezer"},
        blocking=True,
        return_response=True,
    )
    assert answer == {"ok": True, "incident": 7, "result": "created"}
    sent = await hub.wait_for("action")
    assert sent["data"] == {
        "action": "trigger",
        "service": "Appliances",
        "title": "Freezer above -10 °F",
        "severity": "critical",
        "dedup": "freezer",
    }


async def test_the_hubs_errors_reach_the_caller(hass, hub, entry):
    hub.answer = lambda data: (False, 'there\'s no Lockdown service called "Garage"')
    with pytest.raises(HomeAssistantError, match='Lockdown: there\'s no Lockdown service called "Garage"'):
        await hass.services.async_call(DOMAIN, "trigger", {"service": "Garage", "title": "x"}, blocking=True)


async def test_acknowledge_and_resolve_by_number_or_dedup(hass, hub, entry):
    await hass.services.async_call(DOMAIN, "acknowledge", {"incident": 7}, blocking=True)
    await hass.services.async_call(DOMAIN, "resolve", {"service": "Appliances", "dedup": "freezer"}, blocking=True)
    actions = [m["data"] for m in hub.received if m["type"] == "action"]
    assert actions == [
        {"action": "acknowledge", "incident": 7},
        {"action": "resolve", "service": "Appliances", "dedup": "freezer"},
    ]
    with pytest.raises(Exception):
        await hass.services.async_call(DOMAIN, "resolve", {"service": "Appliances"}, blocking=True)


async def test_an_automation_is_named_as_the_source(hass, hub, entry):
    assert await async_setup_component(
        hass,
        "automation",
        {
            "automation": {
                "alias": "Freezer too warm",
                "trigger": {"platform": "event", "event_type": "freezer_warm"},
                "action": {"action": "lockdown.trigger", "data": {"service": "Appliances", "title": "Freezer warm"}},
            }
        },
    )
    hass.bus.async_fire("freezer_warm")
    await hass.async_block_till_done()
    sent = await hub.wait_for("action")
    assert sent["data"]["context"] == "Freezer too warm"


async def test_without_a_hub_actions_fail_plainly(hass, hub, entry):
    await hass.config_entries.async_unload(entry.entry_id)
    with pytest.raises(HomeAssistantError, match="isn't set up"):
        await hass.services.async_call(DOMAIN, "trigger", {"service": "Appliances", "title": "x"}, blocking=True)
