// Key images, drawn as 144×144 SVG (sharp on every Stream Deck model).
// Colours match the hub page's dark theme; red means CODE RED.

import { alarmFoot, clockTime, level, type StatusView, wrap } from "./model.ts";
import type { AgentAlarm } from "./protocol.ts";

export const LEVEL_COLORS = ["#8a8a8a", "#8a8a8a", "#7fa9dc", "#e2b04a", "#f0883e", "#ff5c5c"];
const GREEN = "#3fb950";
const GREY = "#6e6e6e";
const AMBER = "#f0a020";
const RED = "#e01e1e";
const FONT = `font-family="Helvetica Neue, Helvetica, Arial, sans-serif"`;

export function escapeXml(s: string): string {
	return s.replace(/[&<>"']/g, (c) => `&#${c.charCodeAt(0)};`);
}

function svg(body: string, bg = "#000"): string {
	return (
		`<svg xmlns="http://www.w3.org/2000/svg" width="144" height="144" viewBox="0 0 144 144">` +
		`<rect width="144" height="144" fill="${bg}"/>${body}</svg>`
	);
}

/** Stream Deck takes SVG as a data URL. */
export function dataUrl(s: string): string {
	return `data:image/svg+xml;charset=utf8,${encodeURIComponent(s)}`;
}

function text(x: number, y: number, size: number, fill: string, s: string, weight = 700): string {
	return `<text x="${x}" y="${y}" ${FONT} font-size="${size}" font-weight="${weight}" fill="${fill}" text-anchor="middle">${escapeXml(s)}</text>`;
}

/** Red-and-black hazard tape along the top edge. */
function tape(color: string): string {
	let stripes = "";
	for (let x = -16; x < 160; x += 24) {
		stripes += `<polygon points="${x},0 ${x + 12},0 ${x},14 ${x - 12},14" fill="#000"/>`;
	}
	return `<rect width="144" height="14" fill="${color}"/>${stripes}`;
}

/**
 * The status key. `lit` is the flash phase: red keys alternate between
 * a solid red face and a black one while something waits for this person.
 */
export function statusKey(v: StatusView, lit = true): string {
	switch (v.tone) {
		case "offline":
			return svg(
				`<circle cx="72" cy="60" r="34" fill="none" stroke="${GREY}" stroke-width="6" stroke-dasharray="10 8"/>` +
					text(72, 128, 17, GREY, v.label),
			);
		case "hub-offline":
			return svg(
				`<circle cx="72" cy="60" r="34" fill="none" stroke="${GREY}" stroke-width="6" stroke-dasharray="10 8"/>` +
					(v.count > 0 ? text(72, 74, 38, "#ddd", String(v.count)) : "") +
					text(72, 128, 16, GREY, v.label),
			);
		case "clear":
			return svg(
				`<circle cx="72" cy="60" r="36" fill="${GREEN}"/>` +
					`<path d="M54 61 L67 74 L91 48" fill="none" stroke="#000" stroke-width="9" stroke-linecap="round" stroke-linejoin="round"/>` +
					text(72, 128, 17, GREEN, v.label),
			);
		case "amber":
			return svg(
				`<circle cx="72" cy="60" r="36" fill="none" stroke="${AMBER}" stroke-width="8"/>` +
					text(72, 76, 44, AMBER, String(v.count)) +
					text(72, 128, 18, AMBER, v.label),
			);
		case "red": {
			const fg = lit ? "#000" : RED;
			return svg(
				tape(RED) +
					text(72, 86, 60, fg, String(v.count), 800) +
					text(72, 128, 17, fg, v.label, 800),
				lit ? RED : "#000",
			);
		}
	}
}

/** A per-alarm key: level band, title, then the state or what a press does. */
export function alarmKey(a: AgentAlarm, sheetOpen: boolean): string {
	const n = level(a);
	const color = LEVEL_COLORS[n] ?? GREY;
	const dim = a.held || (a.acked_by_me && !sheetOpen);
	const band = n >= 5 ? tape(color) + `<rect y="14" width="144" height="22" fill="${color}"/>` : `<rect width="144" height="36" fill="${color}"/>`;
	const head =
		text(a.is_drill ? 30 : 72, 29, 21, "#000", `L${n}`, 800) +
		(a.is_drill ? `<rect x="58" y="12" width="78" height="22" rx="3" fill="#ffd400"/>` + text(97, 29, 16, "#000", "DRILL", 800) : "");
	const title = wrap(a.title, 13, 3);
	const lines = title.map((l, i) => text(72, 60 + i * 21, 18, dim ? "#999" : "#fff", l, 600)).join("");
	const foot = alarmFoot(a, sheetOpen);
	const footColor = sheetOpen ? "#000" : a.acked_by_me || a.held ? "#888" : color;
	const footBg = sheetOpen ? `<rect y="114" width="144" height="30" fill="#fff"/>` : "";
	// The time fits under one or two lines of title.
	const time = sheetOpen || title.length > 2 ? "" : text(72, 110, 14, "#888", clockTime(a.fired_at), 500);
	const border = sheetOpen ? `<rect x="2" y="2" width="140" height="140" fill="none" stroke="#fff" stroke-width="4"/>` : "";
	return svg(band + head + lines + time + footBg + text(72, 135, 16, footColor, foot, 800) + border);
}

/** A per-alarm key with no alarm to show. */
export function emptyKey(): string {
	return svg(`<rect x="52" y="70" width="40" height="4" rx="2" fill="#333"/>`);
}

/** "All clear" opens the hub page's sheet, which asks for a reason. */
export function allClearKey(enabled: boolean): string {
	const c = enabled ? GREEN : "#444";
	return svg(
		`<rect x="22" y="22" width="100" height="70" rx="10" fill="none" stroke="${c}" stroke-width="7"/>` +
			text(72, 68, 22, c, "CLEAR", 800) +
			text(72, 126, 17, enabled ? "#ddd" : "#555", "ALL CLEAR"),
	);
}

/** "Test alarm" opens Settings › Test alarm on the hub page. */
export function testKey(enabled: boolean): string {
	const c = enabled ? "#ffd400" : "#444";
	return svg(
		`<rect x="24" y="26" width="96" height="58" rx="6" fill="${c}"/>` +
			text(72, 64, 22, "#000", "DRILL", 800) +
			text(72, 126, 17, enabled ? "#ddd" : "#555", "TEST ALARM"),
	);
}
