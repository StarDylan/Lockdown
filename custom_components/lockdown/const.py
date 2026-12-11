"""Constants for the Lockdown integration (docs/homeassistant.md)."""

DOMAIN = "lockdown"
VERSION = "0.3.0"

CONF_URL = "url"
CONF_TOKEN = "token"

# Dispatcher signals, each followed by the config entry ID.
SIGNAL_SNAPSHOT = "lockdown_snapshot_{}"
SIGNAL_INCIDENT = "lockdown_incident_{}"
SIGNAL_CONNECTION = "lockdown_connection_{}"

# Entities a person's presence can come from (the hub's Presence tab).
PRESENCE_DOMAINS = (
    "person",
    "device_tracker",
    "binary_sensor",
    "input_boolean",
    "input_select",
    "calendar",
    "schedule",
)

# How long an action waits for the hub, and the keepalive period.
ACTION_TIMEOUT = 15
PING_EVERY = 30
# Reconnect backoff, in seconds.
BACKOFF_FIRST = 1
BACKOFF_MAX = 60
# How long the hub must be out of reach before the entities show it.
DISCONNECTED_AFTER = 300

ACK_PREFIX = "LOCKDOWN_ACK_"
EVENT_PUSH_ACTION = "mobile_app_notification_action"

EVENT_TYPES = ["triggered", "acknowledged", "escalated", "resolved"]
