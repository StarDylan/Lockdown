// Lockdown's Stream Deck plugin (D56). It talks only to the
// desktop agent on this computer (D35); see docs/clients.md.

import streamDeck from "@elgato/streamdeck";
import { StatusAction } from "./actions.ts";
import { AgentLink } from "./agent.ts";
import { Board } from "./board.ts";

const log = streamDeck.logger.createScope("lockdown");
let board: Board;
const link = new AgentLink({
	onStatus: (s) => board.set(s),
	log: (m) => log.info(m),
});
board = new Board(link);

streamDeck.actions.registerAction(new StatusAction(board));

link.start();
void streamDeck.connect();
