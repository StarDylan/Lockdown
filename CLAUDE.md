# Notes for agents working on Lockdown

> **On the `lockdown-v2` branch, v2 is being written: a rewrite as its own PagerDuty-style incident system.** Read `docs/v2/README.md`, `docs/v2/decisions.md` (V1 onwards, which override the v1 decisions below where they conflict) and `docs/v2/roadmap.md` first. On this branch: there is no MQTT, no Grafana API and there are no safety rules (V3, V8, V10). Levels are urgency (high/low) and priority (P1–P5) (V6). Alerts come in through the trigger API (`docs/v2/api.md`). The UI is light mode only and follows PagerDuty (`docs/v2/ui.md`). Work on `lockdown-v2`, not `main`. The Home Assistant integration (`custom_components/lockdown`, Python) is tested with `pip install -r tests/lockdown_ha/requirements.txt`, then `cd tests/lockdown_ha && python -m pytest`, and linted with `ruff format --check` and `ruff check`; its files follow the 300-line rule too. The desktop agent and Stream Deck plugin speak protocol v2 (`docs/v2/clients.md`); their checks below are unchanged. The rest of this file describes v1 and still holds for the clients, the build rules (300-line files, fmt, clippy, tests), Rust, OIDC and 12-hour times.

The owner is Dylan. The plan came from a long design conversation, and every decision from it is recorded in `docs/decisions.md`. All five phases are built: the hub and its web page (`crates/hub`), the desktop agent (`crates/agent`, not yet run on the Mac), the Stream Deck plugin (`streamdeck/`), and the Home Assistant blueprints, Grafana dashboard and nightly backups. What's left is trying them against the real systems; `docs/roadmap.md` lists it. Work directly on `main` (D50). All docs live in `docs/` (D37); this file stays at the root because Claude Code reads it here.

## Before you write code
1. Read `docs/decisions.md`. Decisions marked **Owner** come from Dylan and must not be changed without asking. Decisions marked **Proposed** are the planning agent's recommendations that Dylan hasn't explicitly confirmed. Follow them unless you find a concrete reason not to, and if you change one, say so.
2. Read `docs/roadmap.md`, which gives the next phase, its acceptance criteria and the open questions.
3. The other docs are the specification. Keep them in sync when the design changes, and add new decisions to `docs/decisions.md`.

## Non-negotiables
- **Grafana-first, plus Home Assistant and the API.** Alarms come from Grafana alert rules, from Home Assistant automations over MQTT (`lockdown/alarms/raise`, D62; the blueprints in `homeassistant/`), or from people's scripts through the API (`POST /api/v1/alarms`, D61). The last two behave like Grafana alerts and are marked `source: mqtt` or `api`. Drills are always labelled as drills.
- **Levels are E, P-high, P-medium and P-low** (D63). The older names (`p1`, `critical`…) still parse, and the wire format to the agents keeps them.
- **Everything a person does happens in a GUI: no config files, and nothing needs an API call (D44).** The JSON API (`/api/v1`, D60) is an extra for people's own scripts: it reads and acts on alarms, raises real ones (D61) and starts drills, but never changes setup. Grafana owns rules, levels, quiet hours and silences. The hub page owns people, devices, escalation policies and each person's notification rules (D55). Home Assistant owns light behaviour. The compose file (`compose.sample.yml` is the sample) holds only connection details and secrets.
- **Safety rules** (`docs/routing.md` § Safety rules) can't be overridden by any escalation policy, notification rule or setting. Test them.
- **Desktop agent resource budget** (`docs/desktop-agent.md`): under 15 MB idle memory, about 0% idle CPU, one network connection, no web view, Electron, Node or Python. It is checked by hand on the Mac and the Windows PC; the desktop agents don't run in CI (D43).
- **The Stream Deck plugin talks only to the local agent**, never to the hub.
- **12-hour AM/PM times** everywhere a person sees a time: UI, pushes, docs and examples.
- **Presence comes from Home Assistant** (any entity, D45). The desktop agents report only computer signals: online, in use, alarms showing (D48). No mic or camera.
- **Sign-in is OIDC** (D46); admins are the `lockdown-admin` group (D49).
- **Rust** for the hub and the desktop agent. The Stream Deck plugin is TypeScript because Elgato's SDK requires it.
- Nothing faces the internet. Mosquitto stays on the internal Docker network. The hub's port is reachable only on the LAN and the tailnet.

## Building and testing
- **Keep every file under 300 lines** (D51). Split by responsibility into a module directory when one grows (see `crates/hub/src/engine/`).
- `cargo fmt --all --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test` must pass; CI (`.woodpecker/hub.yaml`) runs all three, then builds and pushes the image with Dylan's `zot-publish` plugin.
- Engine behaviour is tested in `crates/hub/src/engine_tests/` against fake Grafana and Home Assistant with a hand-moved clock. Add a scenario there for any new routing or lifecycle behaviour.
- `docker build -f crates/hub/Dockerfile .` builds the image from the repo root.
- The Stream Deck plugin (`streamdeck/`, Node 22.18+): `npm ci`, then `npm run check`, `npm test` (builds it and runs it against a fake Stream Deck app and agent) and `npm run validate`; CI is `.woodpecker/streamdeck.yaml`, which on `main` also packs the installer and publishes it to S3 with Dylan's `artifact-publish` plugin (`public` bucket, `lockdown/streamdeck/branch/main/`). Keep package scripts free of `npm run` so pnpm works too. Its message types mirror `crates/protocol/src/deck.rs`, and `streamdeck/fixtures/status.json` is checked by both sides, so change them together.
- The agent isn't a default workspace member, so plain `cargo` commands skip it. Check it with `cargo clippy -p lockdown-agent --no-default-features --all-targets --target <aarch64-apple-darwin|x86_64-pc-windows-msvc> -- -D warnings` (no C toolchain needed without the `tls` feature), and `cargo test -p lockdown-agent --no-default-features` runs its tests on Linux.

## People in examples
"Dylan" is the owner and admin. "Sam" is a made-up second household member used in examples, not a real configured person.
