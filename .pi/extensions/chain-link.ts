/**
 * chain-link — how a link of qwe's continuous run (skill `chain-run`) starts the next one in pi.
 *
 * pi has no `spawn_session`: a link ends by replacing itself. `spawn_chain_link` records the
 * request, `agent_settled` dispatches `/chain-spawn`, and the command calls `ctx.newSession` —
 * this same window becomes link N+1 with an empty context and the kickoff prompt. The new
 * session gets a `chain-link` marker (its number, the master sha, the directory it was born
 * in) and a name; a link that dies on a quota error writes the hold line into NOTES.md.
 */

import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import type { ExtensionAPI, ExtensionCommandContext, ExtensionContext } from "@earendil-works/pi-coding-agent";
import { Type, type Static } from "typebox";

const MARKER = "chain-link";
const DEAD = "chain-link-dead";
const NOTES = "NOTES.md";
/** The error the chain expects to stop on: the plan's quota (`exceed quota limit`). */
const QUOTA = /quota|usage.?limit/i;
/** An error already on these lines of NOTES.md is not written a second time. */
const HOLD = "цепочка остановлена";

type Marker = { link: number; masterSha: string; main: string; parent: string | null; spawnedAt: string };
type Request = { link: number; masterSha: string };

let pending: Request | undefined;
/** The last assistant error of the current run, cleared when a run starts. */
let lastError: string | undefined;

const title = (link: number) => `qwe обзор №${link} — непрерывный прогон`;

const kickoff = (link: number, masterSha: string) =>
	`Ты — звено №${link} непрерывного прогона qwe. Загрузи скилл chain-run и следуй его протоколу звена. ` +
	`master на старте: ${masterSha}. Форма — по директивам из NOTES «След сессии» (свежайший steer решает).`;

/** The marker of the session itself — the last one on its branch. */
function linkOf(ctx: ExtensionContext): Marker | undefined {
	const entries = ctx.sessionManager.getBranch();
	for (let i = entries.length - 1; i >= 0; i--) {
		const entry = entries[i] as { type?: string; customType?: string; data?: unknown };
		if (entry.type !== "custom" || entry.customType !== MARKER) continue;
		const data = entry.data as Partial<Marker> | undefined;
		if (typeof data?.link !== "number" || typeof data.main !== "string") return undefined;
		return data as Marker;
	}
	return undefined;
}

/** One line at the very top of NOTES.md, once: the chain's record of why it stands. */
function holdInNotes(marker: Marker, line: string): boolean {
	const path = resolve(marker.main, NOTES);
	if (!existsSync(path)) return false;
	const text = readFileSync(path, "utf8");
	if (text.split("\n").slice(0, 5).some((existing) => existing.includes(HOLD))) return true;
	writeFileSync(path, `${line}\n\n${text}`);
	return true;
}

const spawnParameters = Type.Object({
	link: Type.Integer({ minimum: 1, description: "the number of the next link, N+1" }),
	master_sha: Type.String({ description: "master's `git rev-parse --short HEAD` the next link starts from" }),
});

export default function chainLink(pi: ExtensionAPI) {
	pi.registerTool({
		name: "spawn_chain_link",
		label: "Spawn chain link",
		description:
			"End this link of qwe's continuous run by starting the next one: when this turn ends, this window becomes link N+1 with an empty context and the chain-run kickoff prompt. The link-tail agent's report must have arrived first — the spawn is the link's last act. End the turn right after calling it.",
		parameters: spawnParameters,
		async execute(_toolCallId, params: Static<typeof spawnParameters>, _signal, _onUpdate, ctx) {
			if (pending) {
				return {
					content: [{ type: "text", text: `Link №${pending.link} is already queued for this turn: it starts when the turn ends.` }],
					details: {},
				};
			}
			if (!ctx.sessionManager.getSessionFile()) {
				return {
					content: [{ type: "text", text: "This session is not persisted (--no-session): there is no session to record as the parent." }],
					details: {},
				};
			}
			pending = { link: params.link, masterSha: params.master_sha.trim() };
			return {
				content: [
					{
						type: "text",
						text: `Link №${params.link} starts in this window when this turn ends — stop here and end the turn: the session is replaced, and nothing after it reaches this one.`,
					},
				],
				details: { link: params.link, masterSha: pending.masterSha },
				terminate: true,
			};
		},
	});

	pi.registerCommand("chain-spawn", {
		description: "Start the next link of the continuous run in this window: /chain-spawn <N> <master sha>",
		handler: async (args, ctx) => {
			const [number, sha, ...rest] = args.trim().split(/\s+/);
			const request = pending ?? (number && sha && rest.length === 0 ? { link: Number(number), masterSha: sha } : undefined);
			pending = undefined;
			if (!request || !Number.isInteger(request.link) || request.link < 1) {
				ctx.ui.notify("Usage: /chain-spawn <номер звена> <master sha> — либо вызови инструмент spawn_chain_link", "warning");
				return;
			}
			await spawn(ctx, request);
		},
	});

	// Sent from agent_settled, the command runs while the agent is idle; expandPromptTemplates
	// dispatches it as a command, not as model input.
	pi.on("agent_settled", () => {
		if (!pending) return;
		pi.sendUserMessage("/chain-spawn", { expandPromptTemplates: true });
	});

	pi.on("session_start", async (_event, ctx) => {
		const marker = linkOf(ctx);
		if (!marker || pi.getSessionName() === title(marker.link)) return;
		pi.setSessionName(title(marker.link));
	});

	pi.on("agent_start", () => {
		lastError = undefined;
	});

	pi.on("message_end", async (event) => {
		if (event.message.role !== "assistant") return;
		if (event.message.stopReason === "error") lastError = event.message.errorMessage || "unknown error";
	});

	// A link whose run ended in an error stands still: nothing wakes it. The chain's expected
	// stop — the plan's quota — goes into NOTES.md; any other error is only shown.
	pi.on("agent_settled", async (_event, ctx) => {
		const error = lastError;
		lastError = undefined;
		const marker = linkOf(ctx);
		if (!marker || !error) return;
		const quota = QUOTA.test(error);
		pi.appendEntry(DEAD, { link: marker.link, quota, error, at: new Date().toISOString() });
		const reason = `звено №${marker.link} остановилось: ${error.split("\n")[0].slice(0, 200)}`;
		if (!quota) {
			ctx.ui?.notify(`${reason}. Это не квота — разберись и продолжи сессию сообщением.`, "error");
			return;
		}
		const model = `${ctx.model?.provider ?? "?"}/${ctx.model?.id ?? "?"}`;
		const written = holdInNotes(marker, `${HOLD}: квота плана ${model}, звено №${marker.link}, ${new Date().toISOString().slice(0, 10)}`);
		ctx.ui?.notify(
			written ? `${reason}. Строка записана в начало NOTES.md — закоммить её и перезапусти цепочку, когда появятся токены.` : `${reason}. NOTES.md не найден в ${marker.main} — запиши остановку руками.`,
			"error",
		);
	});
}

async function spawn(ctx: ExtensionCommandContext, request: Request) {
	const parent = ctx.sessionManager.getSessionFile();
	const marker: Marker = {
		link: request.link,
		masterSha: request.masterSha,
		main: ctx.cwd,
		parent,
		spawnedAt: new Date().toISOString(),
	};
	const prompt = kickoff(request.link, request.masterSha);
	// After the replacement the calling ctx is stale and throws on use; only the cancelled
	// branch leaves it alive.
	const result = await ctx.newSession({
		parentSession: parent ?? undefined,
		setup: async (sm) => {
			sm.appendCustomEntry(MARKER, marker);
		},
		withSession: async (replaced) => {
			await replaced.sendUserMessage(prompt);
		},
	});
	if (result.cancelled) ctx.ui.notify("Другое расширение отменило подмену сессии: звено не родилось.", "warning");
}
