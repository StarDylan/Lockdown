// The status key's images, drawn as 144×144 SVG (sharp on every Stream
// Deck model).
// Colours match the hub page's dark theme; red means CODE RED.

import type { StatusView } from "./model.ts";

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
