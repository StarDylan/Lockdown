"""The connection: hello and the catalog, deliveries, presence states and
phone buttons."""

import asyncio
from datetime import timedelta

from homeassistant.core import ServiceCall
from homeassistant.util import dt as dt_util
from pytest_homeassistant_custom_component.common import MockConfigEntry, async_fire_time_changed

from custom_components.lockdown.const import DOMAIN

from .conftest import LONG_TOKEN


async def test_hello_and_the_catalog(hass, hub):
    hass.services.async_register("notify", "mobile_app_dylans_iphone", lambda call: None)
    hass.services.async_register("notify", "living_room_tv", lambda call: None)
    hass.states.async_set("script.flash_kitchen_red", "off", {"friendly_name": "Flash kitchen lights red"})
    hass.states.async_set("person.dylan", "home", {"friendly_name": "Dylan"})
    hass.states.async_set("sensor.outside_temperature", "41")
    e = MockConfigEntry(domain=DOMAIN, unique_id=DOMAIN, data={"url": hub.url, "token": LONG_TOKEN})
    e.add_to_hass(hass)
    assert await hass.config_entries.async_setup(e.entry_id)
    hello = await hub.wait_for("hello")
    assert hello["version"] == "0.3.0" and hello["ha_version"]
    catalog = await hub.wait_for("catalog")
    assert {"id": "notify.mobile_app_dylans_iphone", "name": "Dylans iphone", "mobile": True} in catalog["notify"]
    assert {"id": "notify.living_room_tv", "name": "Living room tv", "mobile": False} in catalog["notify"]
    assert catalog["scripts"] == [{"id": "script.flash_kitchen_red", "name": "Flash kitchen lights red"}]
    assert {"id": "person.dylan", "name": "Dylan"} in catalog["entities"]
    assert all(not x["id"].startswith("sensor.") for x in catalog["entities"])

    # A new script is reported soon after it appears.
    hub.received.clear()
    hass.states.async_set("script.porch_lights", "off", {"friendly_name": "Porch lights"})
    async_fire_time_changed(hass, dt_util.utcnow() + timedelta(seconds=3))
    catalog = await hub.wait_for("catalog")
    assert {"id": "script.porch_lights", "name": "Porch lights"} in catalog["scripts"]
    await hass.config_entries.async_unload(e.entry_id)


async def test_deliveries_call_services_and_report_back(hass, hub, entry):
    calls: list[ServiceCall] = []
    hass.services.async_register("notify", "mobile_app_dylans_iphone", calls.append)
    data = {"message": "Freezer above -10 °F", "title": "P2 · Appliances · #7", "data": {"tag": "lockdown-7"}}
    await hub.send({"type": "call", "id": 1, "service": "notify.mobile_app_dylans_iphone", "data": data})
    result = await hub.wait_for("call_result", lambda m: m["id"] == 1)
    assert result == {"type": "call_result", "id": 1, "ok": True}
    assert calls[0].data["message"] == "Freezer above -10 °F"
    assert calls[0].data["data"]["tag"] == "lockdown-7"

    await hub.send({"type": "call", "id": 2, "service": "notify.mobile_app_sams_phone", "data": {"message": "x"}})
    result = await hub.wait_for("call_result", lambda m: m["id"] == 2)
    assert result["ok"] is False
    assert result["error"] == "there's no notify.mobile_app_sams_phone service"


async def test_watched_entities_report_their_states(hass, hub, entry):
    hass.states.async_set("person.dylan", "home")
    await hub.send({"type": "watch", "entities": ["person.dylan", "input_boolean.dylan_awake"]})
    first = await hub.wait_for("states")
    assert first["states"] == {"person.dylan": "home", "input_boolean.dylan_awake": "unknown"}
    hass.states.async_set("person.dylan", "not_home")
    await hub.wait_for("states", lambda m: m["states"] == {"person.dylan": "not_home"})


async def test_the_acknowledge_button_is_passed_on(hass, hub, entry):
    hass.bus.async_fire("mobile_app_notification_action", {"action": "SOMETHING_ELSE"})
    hass.bus.async_fire(
        "mobile_app_notification_action", {"action": "LOCKDOWN_ACK_7_3", "sourceDeviceID": "dylans_iphone"}
    )
    msg = await hub.wait_for("push_action")
    assert msg == {"type": "push_action", "action": "LOCKDOWN_ACK_7_3", "device": "dylans_iphone"}
    await asyncio.sleep(0.05)
    assert len([m for m in hub.received if m["type"] == "push_action"]) == 1


async def test_it_answers_pings_and_reconnects(hass, hub, entry):
    await hub.send({"type": "ping"})
    await hub.wait_for("pong")
    hub.received.clear()
    await hub.close()
    await hub.wait_for("hello", timeout=5)
