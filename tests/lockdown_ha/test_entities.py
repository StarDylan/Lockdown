"""The entities follow the hub's snapshot and incident events."""

import asyncio

from homeassistant.helpers import entity_registry as er

SNAPSHOT = {
    "type": "snapshot",
    "open": 2,
    "triggered": 1,
    "acknowledged": 1,
    "highest_urgency": "emergency",
    "worst": 1041,
    "incidents": [
        {
            "number": 1041,
            "title": "Freezer above -10 °F",
            "service": "Appliances",
            "status": "triggered",
            "urgency": "emergency",
            "url": "http://hub/incidents/1041",
        },
    ],
    "services": [
        {"id": 2, "name": "Appliances", "triggered": True, "incident": 1041, "urgency": "emergency"},
        {"id": 3, "name": "Home Safety", "triggered": False, "incident": None, "urgency": None},
    ],
}


async def settle(hass):
    for _ in range(20):
        await hass.async_block_till_done()
        await asyncio.sleep(0.01)


async def test_the_entities_show_the_snapshot(hass, hub, entry):
    await hub.send(SNAPSHOT)
    await settle(hass)
    assert hass.states.get("sensor.lockdown_open_incidents").state == "2"
    assert hass.states.get("sensor.lockdown_open_incidents").attributes["triggered"] == 1
    assert hass.states.get("sensor.lockdown_highest_urgency").state == "emergency"
    assert hass.states.get("sensor.lockdown_highest_urgency").attributes["incident"] == 1041
    assert hass.states.get("binary_sensor.lockdown_emergency_triggered").state == "on"
    assert hass.states.get("binary_sensor.lockdown_connected").state == "on"
    appliances = hass.states.get("binary_sensor.lockdown_appliances")
    assert appliances.state == "on" and appliances.attributes["incident"] == 1041
    assert hass.states.get("binary_sensor.lockdown_home_safety").state == "off"

    quiet = {
        **SNAPSHOT,
        "open": 0,
        "triggered": 0,
        "acknowledged": 0,
        "highest_urgency": "none",
        "worst": None,
        "incidents": [],
        "services": [{**s, "triggered": False} for s in SNAPSHOT["services"]],
    }
    await hub.send(quiet)
    await settle(hass)
    assert hass.states.get("sensor.lockdown_highest_urgency").state == "none"
    assert hass.states.get("binary_sensor.lockdown_appliances").state == "off"
    ids = [e.entity_id for e in er.async_entries_for_config_entry(er.async_get(hass), entry.entry_id)]
    assert len(ids) == len(set(ids)) == 7


async def test_a_deleted_service_loses_its_entity(hass, hub, entry):
    await hub.send(SNAPSHOT)
    await settle(hass)
    assert hass.states.get("binary_sensor.lockdown_home_safety") is not None
    gone = {**SNAPSHOT, "services": SNAPSHOT["services"][:1]}
    await hub.send(gone)
    await settle(hass)
    assert hass.states.get("binary_sensor.lockdown_home_safety") is None
    registry = er.async_get(hass)
    assert registry.async_get("binary_sensor.lockdown_home_safety") is None
    assert hass.states.get("binary_sensor.lockdown_appliances") is not None


async def test_incident_events_fire(hass, hub, entry):
    await hub.send({"type": "incident", "event": "escalated", **SNAPSHOT["incidents"][0]})
    await settle(hass)
    state = hass.states.get("event.lockdown_incident")
    assert state.attributes["event_type"] == "escalated"
    assert state.attributes["number"] == 1041


async def test_losing_the_hub_shows(hass, hub, entry):
    await hub.send(SNAPSHOT)
    await settle(hass)
    await hub.close()
    await settle(hass)
    assert hass.states.get("binary_sensor.lockdown_connected").state == "off"
    assert hass.states.get("sensor.lockdown_open_incidents").state == "unavailable"
