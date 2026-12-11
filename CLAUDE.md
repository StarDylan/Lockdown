# Notes for agents working on Lockdown

Lockdown is a small, self-hosted incident system for a household, in the style of PagerDuty. Sources (Grafana, Home Assistant, scripts) send alerts to integrations on services. The hub groups them into incidents, follows each service's escalation policy, and notifies people through their own notification rules: Home Assistant pushes and scripts, and the desktop agent's banner, popup or CODE RED takeover. A Stream Deck key shows the state. `docs/README.md` is the overview.

The owner is Dylan. Every decision is in `docs/decisions.md`: v2's are V1 onwards, and the v1 decisions that still hold are listed at its top. All five phases are built; what's left is trying them against the real systems (`docs/roadmap.md`). Work on `main`. All docs live in `docs/` (D37); this file stays at the root because Claude Code reads it here.

## Before you write code
1. Read `docs/decisions.md`. Decisions marked **Owner** come from Dylan and must not be changed without asking. Decisions marked **Proposed** are an agent's recommendations that Dylan hasn't explicitly confirmed. Follow them unless you find a concrete reason not to, and if you change one, say so.
2. Read `docs/roadmap.md` for what's built and what's still to try.
3. The other docs are the specification. Keep them in sync when the design changes, and add new decisions to `docs/decisions.md` (the next is V60).

## Non-negotiables
- **Follow PagerDuty.** Services, integrations, escalation policies, incidents and each person's notification rules (V1, V5). The UI is **light mode only** and follows PagerDuty's layout (`docs/ui.md`, V11). There are no on-call schedules.
- **One urgency in three levels** (V43, V44): Emergency (red), Urgent (orange) and Can wait (blue); resolved is green. It decides how people are told, through their rules per level. There's no priority. Severity maps to it in one fixed way (`critical` → Emergency, `error` → Urgent, `warning`/`info` → Can wait).
- **Alerts come in through the trigger API** (`docs/api.md`): `POST /api/v2/alerts` with an integration key, or `POST /v2/enqueue` (PagerDuty Events v2) for Grafana's PagerDuty contact point (V3, V4). Home Assistant calls `lockdown.trigger`. There are no drills (V45).
- **No MQTT, no Grafana API and no hard-wired safety rules** (V3, V8, V10). Notifications follow the policy and the person's rules exactly.
- **Everything a person sets up happens in a GUI** (D44): the hub's pages, HA's integration dialog or Grafana's contact point form. The compose file (`compose.sample.yml`) holds only connection details and secrets. The scripts API (personal `ldk_` tokens) reads and acts on incidents but never changes setup (D60, V39).
- **Secrets are stored hashed and shown once**: integration keys, API tokens, HA and device tokens (V20).
- **Desktop agent resource budget** (`docs/clients.md`, D36): under 15 MB idle memory, about 0% idle CPU, one network connection, no web view, Electron, Node or Python. It's checked by hand on the Mac and the Windows PC; the agents don't run in CI (D43).
- **The Stream Deck plugin talks only to the local agent**, never to the hub (D35).
- **12-hour AM/PM times** everywhere a person sees a time: UI, pushes, docs and examples (D32). The scripts API uses RFC 3339 for machines.
- **Presence comes from Home Assistant** (any entity, D45). The desktop agents report only that they're online and in use (D48). No mic or camera.
- **Sign-in is OIDC** (D46); admins are the `lockdown-admin` group (D49). Computers pair through OIDC and then hold their own token (D47).
- **Rust** for the hub and the desktop agent. The Stream Deck plugin is TypeScript and the Home Assistant integration Python, because their platforms require it.
- **Nothing faces the internet** (D9, D10). The hub's one port is reachable only on the LAN and the tailnet; Home Assistant and the agents connect to it.

## Building and testing
- **Keep every file under 300 lines** (D51): Rust, TypeScript, Python, Slint and templates. Split by responsibility into a module directory when one grows (see `crates/hub/src/engine/`).
- `cargo fmt --all --check`, `cargo clippy --all-targets --locked -- -D warnings` and `cargo test --locked` must pass. CI (`.woodpecker/hub.yaml`) runs all three, then builds and pushes the image with Dylan's `zot-publish` plugin.
- The engine is the only writer of incident state. Its behaviour is tested in `crates/hub/src/engine/tests/` with a hand-moved clock and fake senders; add a scenario there for any new routing or lifecycle behaviour. Pages and APIs are tested through the router (`crates/hub/src/web/tests/`, `api/tests.rs`, `api/scripts/tests.rs`), Home Assistant against a fake HA (`ha/tests/`) and the agents against a fake agent (`agents/tests/`).
- `docker build -f crates/hub/Dockerfile .` builds the image from the repository root.
- The Home Assistant integration (`custom_components/lockdown`): its tests and ruff are pinned in `tests/lockdown_ha/pyproject.toml` and `uv.lock`. Run `cd tests/lockdown_ha && uv run --locked pytest` (building `lru-dict` needs a C compiler), and lint from the root with `uv run --project tests/lockdown_ha ruff format --check` and `uv run --project tests/lockdown_ha ruff check`. CI is `.woodpecker/homeassistant.yaml`.
- The Stream Deck plugin (`streamdeck/`, Node 22.18+): `npm ci`, then `npm run check`, `npm test` (builds it and runs it against a fake Stream Deck app and agent) and `npm run validate`. CI is `.woodpecker/streamdeck.yaml`, which on `main` also packs the installer and publishes it to S3 with Dylan's `artifact-publish` plugin (`public` bucket, `lockdown/streamdeck/branch/main/`). Keep package scripts free of `npm run` so pnpm works too. Its message types mirror `crates/protocol/src/deck.rs`, and `streamdeck/fixtures/status.json` is checked by both sides, so change them together.
- The agent isn't a default workspace member, so plain `cargo` commands skip it. Check it with `cargo clippy -p lockdown-agent --no-default-features --all-targets --target <aarch64-apple-darwin|x86_64-pc-windows-msvc> -- -D warnings` (no C toolchain needed without the `tls` feature), and `cargo test -p lockdown-agent --no-default-features` runs its tests on Linux.

## People in examples
"Dylan" is the owner and admin. "Sam" is a made-up second household member used in examples, not a real configured person.
