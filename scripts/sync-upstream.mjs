#!/usr/bin/env node
import fs from "node:fs";
import path from "node:path";
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { parseMihonExtension, renderMihonDoc } from "./mihon-to-aidoku.mjs";
import { runSmokeTest } from "./smoke-test.mjs";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const ROOT_DIR = path.resolve(__dirname, "..");
const EXTENSIONS_FILE = path.join(ROOT_DIR, "extensions.json");
const CACHE_DIR = path.join(ROOT_DIR, ".cache");
const SCRATCH_UPSTREAM =
	"C:/Users/user/.gemini/antigravity/brain/7e2fff51-f1df-47e0-84d7-a6443bb6fd07/scratch/upstream";

const MIHON_REPO = "https://github.com/keiyoushi/extensions-source.git";
const AIDOKU_REPO = "https://github.com/Aidoku-Community/sources.git";

const DEFAULT_GEMINI_MODELS = [
	"gemini-3.8-flash",
	"gemini-3.7-flash",
	"gemini-3.6-flash",
	"gemini-3.5-flash",
	"gemini-3.5-flash-lite",
];

let cachedDiscoveredModels;
const disabledModels = new Set();
const modelCooldownUntil = new Map();
let preferredWorkingModel = null;

const MAX_CRATE_FILE_CHARS = 45_000;
const MAX_DIFF_CHARS = 100_000;
const MAX_AIDOKU_DIFF_CHARS = 60_000;
const MAX_MIHON_FILES_CHARS = 180_000;
const MAX_ERROR_CHARS = 12_000;
const MAX_COMPILE_ATTEMPTS = 3;

const VALID_SETTING_TYPES = new Set([
	"group",
	"switch",
	"select",
	"multi-select",
	"text",
	"stepper",
	"login",
	"button",
	"link",
	"segment",
	"page",
	"editable-list",
	"picker",
]);

const VALID_FILTER_TYPES = new Set([
	"text",
	"sort",
	"check",
	"select",
	"multi-select",
	"note",
	"genre",
	"group",
	"range",
]);

const FORBIDDEN_084_WEBVIEW_RE =
	/\.(eval_async|add_user_script|set_rule_list|get_cookies|delete_cookie|delete_all_cookies)\s*\(/g;

function runGit(args, cwd) {
	return execFileSync("git", args, {
		cwd,
		encoding: "utf8",
		stdio: ["ignore", "pipe", "pipe"],
	}).trim();
}

function readJson(filePath) {
	return JSON.parse(fs.readFileSync(filePath, "utf8"));
}

function writeJson(filePath, data) {
	fs.writeFileSync(filePath, JSON.stringify(data, null, "\t") + "\n", "utf8");
}

function findOrCloneRepo(cacheName, scratchName, repoUrl, branch, sparsePaths, offlineOnly) {
	const candidates = [
		path.join(CACHE_DIR, cacheName),
		path.join(SCRATCH_UPSTREAM, scratchName),
	];
	let repoDir = candidates.find((p) => fs.existsSync(path.join(p, ".git")));

	if (!repoDir) {
		if (offlineOnly) {
			throw new Error(`Upstream cache not found locally for ${cacheName}`);
		}
		repoDir = path.join(CACHE_DIR, cacheName);
		fs.mkdirSync(CACHE_DIR, { recursive: true });
		console.log(`Cloning ${repoUrl} (treeless sparse checkout)...`);
		runGit(
			[
				"clone",
				"--filter=blob:none",
				"--no-checkout",
				"--sparse",
				"--branch",
				branch,
				repoUrl,
				repoDir,
			],
			ROOT_DIR
		);
	}

	if (!offlineOnly) {
		console.log(`Fetching updates for ${cacheName}...`);
		const isShallow = runGit(["rev-parse", "--is-shallow-repository"], repoDir) === "true";
		const fetchArgs = ["fetch", "--filter=blob:none"];
		if (isShallow) {
			fetchArgs.push("--unshallow");
		}
		fetchArgs.push("origin", branch);
		try {
			runGit(fetchArgs, repoDir);
		} catch {
			runGit(["fetch", "--filter=blob:none", "origin", branch], repoDir);
		}

		if (sparsePaths.length > 0) {
			runGit(["sparse-checkout", "set", "--no-cone", ...sparsePaths], repoDir);
		}
		runGit(["checkout", "-B", branch, "FETCH_HEAD"], repoDir);
	}

	return repoDir;
}

function getLatestCommitForPath(repoDir, relPath) {
	const sha = runGit(["log", "-n", "1", "--format=%H", "--", relPath], repoDir);
	if (sha) return sha;
	return runGit(["rev-parse", "HEAD"], repoDir);
}

function getChangedFilesBetween(repoDir, oldCommit, newCommit, relPath) {
	if (!oldCommit || oldCommit === newCommit) return [];
	try {
		runGit(["cat-file", "-e", `${oldCommit}^{commit}`], repoDir);
	} catch {
		try {
			runGit(["fetch", "--filter=blob:none", "origin", oldCommit], repoDir);
		} catch {
			return [relPath];
		}
	}
	const out = runGit(["diff", "--name-only", oldCommit, newCommit, "--", relPath], repoDir);
	return out
		.split(/\r?\n/)
		.map((s) => s.trim())
		.filter(Boolean);
}

function updateMirrorSettings(crateDir, mihonMirrors) {
	const settingsPath = path.join(crateDir, "res", "settings.json");
	if (!fs.existsSync(settingsPath) || !Array.isArray(mihonMirrors) || mihonMirrors.length === 0) {
		return false;
	}

	const settings = readJson(settingsPath);
	if (!Array.isArray(settings)) return false;

	const deduped = Array.from(new Set(mihonMirrors));
	let changed = false;
	const walk = (items) => {
		for (const item of items) {
			if (!item || typeof item !== "object") continue;
			if (item.key === "mirror" && item.type === "select" && Array.isArray(item.values)) {
				const formatTitle = (u) => u.replace(/^https?:\/\//, "").replace(/\/+$/, "");
				if (typeof item.default === "string" && !deduped.includes(item.default)) {
					item.default = deduped[0];
					item.values = [...deduped];
					if (Array.isArray(item.titles)) {
						item.titles = deduped.map(formatTitle);
					}
					changed = true;
				} else {
					const missing = deduped.filter((u) => !item.values.includes(u));
					if (missing.length > 0) {
						item.values.push(...missing);
						if (Array.isArray(item.titles)) {
							for (const u of missing) {
								item.titles.push(formatTitle(u));
							}
						}
						changed = true;
					}
				}
			}
			if (Array.isArray(item.items)) {
				walk(item.items);
			}
		}
	};
	walk(settings);

	if (changed) {
		writeJson(settingsPath, settings);
	}
	return changed;
}

function syncBaseUrls(crateDir, info) {
	const sourceJsonPath = path.join(crateDir, "res", "source.json");
	if (!fs.existsSync(sourceJsonPath)) return false;

	const srcManifest = readJson(sourceJsonPath);
	const manifestInfo = srcManifest.info || {};
	let changed = false;

	const mihonPrimary = info.baseUrl;
	const mihonMirrors = Array.isArray(info.mirrors) && info.mirrors.length > 0 ? info.mirrors : [];

	let previousUrl = null;
	if (typeof manifestInfo.url === "string" && mihonPrimary && manifestInfo.url !== mihonPrimary) {
		previousUrl = manifestInfo.url;
		manifestInfo.url = mihonPrimary;
		changed = true;
	} else if (Array.isArray(manifestInfo.urls) && mihonMirrors.length > 0) {
		const missing = mihonMirrors.filter((u) => !manifestInfo.urls.includes(u));
		if (missing.length > 0) {
			previousUrl = manifestInfo.urls[0];
			manifestInfo.urls = Array.from(new Set([...manifestInfo.urls, ...missing]));
			changed = true;
		}
	}

	if (changed) {
		srcManifest.info = manifestInfo;
		writeJson(sourceJsonPath, srcManifest);

		if (previousUrl && mihonPrimary) {
			const rustDir = path.join(crateDir, "src");
			if (fs.existsSync(rustDir)) {
				for (const f of fs.readdirSync(rustDir)) {
					if (!f.endsWith(".rs")) continue;
					const rp = path.join(rustDir, f);
					const code = fs.readFileSync(rp, "utf8");
					const updated = code.replaceAll(`"${previousUrl}"`, `"${mihonPrimary}"`);
					if (updated !== code) {
						fs.writeFileSync(rp, updated, "utf8");
						console.log(`  [url] Updated "${previousUrl}" -> "${mihonPrimary}" in src/${f}`);
					}
				}
			}
		}
	}

	if (updateMirrorSettings(crateDir, mihonMirrors)) {
		console.log(`  [mirror] Synced mirror options in res/settings.json`);
		changed = true;
	}

	return changed;
}

function collectFilesMap(baseDir, filterFn, prefix = "") {
	const files = {};
	if (!fs.existsSync(baseDir)) return files;

	const walk = (dir) => {
		const entries = fs.readdirSync(dir, { withFileTypes: true }).sort((a, b) =>
			a.name.localeCompare(b.name)
		);
		for (const item of entries) {
			const full = path.join(dir, item.name);
			if (item.isDirectory()) {
				walk(full);
				continue;
			}
			if (!item.isFile()) continue;
			const rel = path.relative(baseDir, full).replace(/\\/g, "/");
			if (!filterFn(item.name, rel)) continue;
			const key = prefix ? `${prefix}/${rel}` : rel;
			files[key] = fs.readFileSync(full, "utf8");
		}
	};

	walk(baseDir);
	return files;
}

function collectCrateFiles(crateDir) {
	const files = {};
	for (const sub of ["src", "res", "assets"]) {
		const subFiles = collectFilesMap(
			path.join(crateDir, sub),
			(name) => !/\.(png|jpg|jpeg|webp|gif|aix|wasm)$/i.test(name),
			sub
		);
		Object.assign(files, subFiles);
	}
	return files;
}

function collectMihonFiles(mihonDir) {
	return collectFilesMap(mihonDir, (name) => {
		const lower = name.toLowerCase();
		return (
			lower.endsWith(".kt") ||
			lower.endsWith(".kts") ||
			lower.endsWith(".js") ||
			lower === "build.gradle" ||
			lower === "build.gradle.kts"
		);
	});
}

function formatMihonFilesBlock(mihonFiles, maxTotalChars, preferSmallFirst = false) {
	const sorted = Object.entries(mihonFiles).sort(([a, ca], [b, cb]) => {
		const rank = (rel) => {
			if (rel.endsWith(".kt") || rel.endsWith(".js")) return 0;
			if (rel.toLowerCase().includes("gradle")) return 1;
			return 2;
		};
		return (
			rank(a) - rank(b) ||
			(preferSmallFirst ? ca.length - cb.length : 0) ||
			a.localeCompare(b)
		);
	});

	let total = 0;
	const blocks = [];
	const omitted = [];

	for (const [rel, content] of sorted) {
		const ext = rel.endsWith(".js") ? "javascript" : rel.endsWith(".kt") ? "kotlin" : "";
		const block = `### ${rel}\n\`\`\`${ext}\n${content}\n\`\`\``;
		if (total + block.length > maxTotalChars) {
			if (total === 0) {
				const sliceLen = Math.max(1000, maxTotalChars - rel.length - 64);
				blocks.push(
					`### ${rel} (truncated)\n\`\`\`${ext}\n${content.slice(0, sliceLen)}\n\`\`\``
				);
				total = maxTotalChars;
			} else {
				omitted.push(rel);
			}
			continue;
		}
		blocks.push(block);
		total += block.length + 2;
	}

	if (omitted.length > 0) {
		blocks.push(`_Omitted due to context budget: ${omitted.join(", ")}_`);
	}

	return blocks.join("\n\n");
}

function isBefore090(versionStr) {
	const parts = String(versionStr || "0.7.1")
		.trim()
		.split(".")
		.map((n) => Number.parseInt(n, 10) || 0);
	const major = parts[0] ?? 0;
	const minor = parts[1] ?? 0;
	return major === 0 && minor < 9;
}

function validateUiSchema(items, spec, errors) {
	if (!Array.isArray(items)) {
		errors.push(`${spec.file} root must be a JSON array`);
		return;
	}
	const [keyA, keyB] = spec.pairKeys;
	const walk = (list) => {
		for (const item of list) {
			if (!item || typeof item !== "object" || Array.isArray(item)) {
				errors.push(`${spec.file} contains a non-object entry`);
				continue;
			}
			const label = item[spec.nameKeys[0]] || item[spec.nameKeys[1]] || "?";
			if (typeof item.type !== "string" || !spec.validTypes.has(item.type)) {
				errors.push(`${spec.file}: invalid type "${String(item.type || "")}" on "${label}"`);
			}
			if (
				spec.requiredGroupChild &&
				item.type === "group" &&
				spec.childKey in item &&
				!Array.isArray(item[spec.childKey])
			) {
				errors.push(`${spec.file}: group "${label}" has non-array ${spec.childKey}`);
			}
			if (
				Array.isArray(item[keyA]) &&
				Array.isArray(item[keyB]) &&
				item[keyA].length !== item[keyB].length
			) {
				errors.push(
					`${spec.file}: "${label}" has mismatched ${keyA} (${item[keyA].length}) and ${keyB} (${item[keyB].length}) lengths`
				);
			}
			if (Array.isArray(item[spec.childKey])) {
				walk(item[spec.childKey]);
			}
		}
	};
	walk(items);
}

function hasStandardRustTests(crateDir) {
	const rustFiles = collectFilesMap(path.join(crateDir, "src"), (name) =>
		name.toLowerCase().endsWith(".rs")
	);
	return Object.values(rustFiles).some((code) => /^\s*#\[test\]/m.test(code));
}

function checkAidoku084Compat(entry, crateDir) {
	const errors = [];

	const resFiles = collectFilesMap(path.join(crateDir, "res"), (name) =>
		name.toLowerCase().endsWith(".json")
	);
	const parsedRes = {};
	for (const [rel, raw] of Object.entries(resFiles)) {
		try {
			parsedRes[rel] = JSON.parse(raw);
		} catch (err) {
			errors.push(`Invalid JSON in res/${rel}: ${err.message}`);
		}
	}

	if (parsedRes["settings.json"] !== undefined) {
		validateUiSchema(
			parsedRes["settings.json"],
			{
				file: "res/settings.json",
				validTypes: VALID_SETTING_TYPES,
				childKey: "items",
				requiredGroupChild: true,
				pairKeys: ["values", "titles"],
				nameKeys: ["key", "title"],
			},
			errors
		);
	}
	if (parsedRes["filters.json"] !== undefined) {
		validateUiSchema(
			parsedRes["filters.json"],
			{
				file: "res/filters.json",
				validTypes: VALID_FILTER_TYPES,
				childKey: "filters",
				requiredGroupChild: false,
				pairKeys: ["options", "ids"],
				nameKeys: ["name", "id"],
			},
			errors
		);
	}

	if (isBefore090(entry.minAppVersion || "0.7.1")) {
		const rustFiles = collectFilesMap(path.join(crateDir, "src"), (name) =>
			name.toLowerCase().endsWith(".rs")
		);
		let usesDynamicSettings = false;
		let usesLoginSetting = false;

		for (const [rel, code] of Object.entries(rustFiles)) {
			const matches = code.match(FORBIDDEN_084_WEBVIEW_RE);
			if (matches && matches.length > 0) {
				const unique = Array.from(new Set(matches.map((m) => m.replace(/^\.|\s*\($/g, ""))));
				errors.push(
					`src/${rel} calls Aidoku 0.9.0-only WebView method(s) [${unique.join(", ")}] while minAppVersion=${entry.minAppVersion || "0.7.1"}`
				);
			}
			if (/\bDynamicSettings\b/.test(code)) usesDynamicSettings = true;
			if (/\bLoginSetting\b/.test(code)) usesLoginSetting = true;
		}

		const settingsJson = resFiles["settings.json"];
		if (settingsJson && /"type"\s*:\s*"login"/.test(settingsJson)) {
			usesLoginSetting = true;
		}
		if (usesDynamicSettings && usesLoginSetting) {
			errors.push(
				`DynamicSettings cannot be combined with LoginSetting / "type":"login" when minAppVersion < 0.9.0 (Postcard ABI breaks Settings on Aidoku 0.8.4).`
			);
		}
	}

	const jsAssets = collectFilesMap(path.join(crateDir, "assets"), (name) =>
		name.toLowerCase().endsWith(".js")
	);
	for (const [rel, code] of Object.entries(jsAssets)) {
		try {
			new Function(code);
		} catch (err) {
			errors.push(`Invalid JS syntax in assets/${rel}: ${err.message}`);
		}
	}

	return { ok: errors.length === 0, errors };
}

function restoreBackups(backups) {
	for (const [abs, prev] of backups.entries()) {
		if (prev === null) {
			fs.rmSync(abs, { force: true });
		} else {
			fs.mkdirSync(path.dirname(abs), { recursive: true });
			fs.writeFileSync(abs, prev, "utf8");
		}
	}
}

function resolveSafeCrateRelPath(crateDir, relPath) {
	if (typeof relPath !== "string") return null;
	const normalized = relPath.replace(/\\/g, "/").replace(/^\.\/+/, "");
	if (
		!normalized.startsWith("src/") &&
		!normalized.startsWith("res/") &&
		!normalized.startsWith("assets/")
	) {
		return null;
	}
	if (normalized === "res/source.json") return null;
	const abs = path.resolve(crateDir, normalized);
	const crateRoot = path.resolve(crateDir) + path.sep;
	if (!abs.startsWith(crateRoot)) return null;
	return { relPath: normalized, abs };
}

function parseGeminiJson(rawText) {
	try {
		return JSON.parse(rawText);
	} catch {
		const match = rawText.match(/```(?:json)?\s*([\s\S]*?)```/i);
		if (match) {
			return JSON.parse(match[1].trim());
		}
		throw new Error("invalid-gemini-json");
	}
}

function rankGeminiModel(id) {
	const isStandard = /(?:^|-)(?:flash|pro)\b/i.test(id) ? 0 : 1;
	const verMatch = id.match(/^gemini-(\d+)(?:\.(\d+))?/i);
	const versionScore = verMatch
		? Number(verMatch[1]) * 100 + Number(verMatch[2] ?? 0)
		: 0;
	const isLite = /(?:^|-)lite\b/i.test(id) ? 1 : 0;
	const tier = /(?:^|-)flash\b/i.test(id) ? 0 : /(?:^|-)pro\b/i.test(id) ? 1 : 2;
	const isUnstable = /(preview|exp)/i.test(id) ? 1 : 0;
	return { isStandard, versionScore, isLite, tier, isUnstable };
}

async function discoverGeminiModels(apiKey) {
	if (cachedDiscoveredModels !== undefined) {
		return cachedDiscoveredModels;
	}

	const excludedRe =
		/(embed|imagen|veo|tts|audio|live|robotics|computer-use|image|vision|aqa|gemma|deep-research|nano|transcribe|omni|music|lyria|banana)/i;

	try {
		const url = `https://generativelanguage.googleapis.com/v1beta/models?key=${encodeURIComponent(apiKey)}&pageSize=100`;
		const resp = await fetch(url, { signal: AbortSignal.timeout(20_000) });
		if (!resp.ok) {
			cachedDiscoveredModels = null;
			return null;
		}
		const data = await resp.json();
		const candidates = [];
		for (const m of data?.models || []) {
			if (
				!Array.isArray(m?.supportedGenerationMethods) ||
				!m.supportedGenerationMethods.includes("generateContent") ||
				typeof m?.name !== "string" ||
				!m.name.startsWith("models/gemini-")
			) {
				continue;
			}
			const id = m.name.slice("models/".length);
			if (/^gemini-[12]\./i.test(id)) continue;
			if (excludedRe.test(id)) continue;
			candidates.push(id);
		}

		const ranked = Array.from(new Set(candidates))
			.sort((a, b) => {
				const ra = rankGeminiModel(a);
				const rb = rankGeminiModel(b);
				return (
					ra.isStandard - rb.isStandard ||
					ra.isLite - rb.isLite ||
					ra.tier - rb.tier ||
					rb.versionScore - ra.versionScore ||
					ra.isUnstable - rb.isUnstable ||
					a.localeCompare(b)
				);
			})
			.slice(0, 10);

		if (ranked.length > 0) {
			console.log(`  [ai] Discovered models: ${ranked.join(", ")}`);
			cachedDiscoveredModels = ranked;
		} else {
			cachedDiscoveredModels = null;
		}
		return cachedDiscoveredModels;
	} catch {
		cachedDiscoveredModels = null;
		return null;
	}
}

function parseRateLimitInfo(errText, headers) {
	const text = String(errText || "");
	const isHardQuota = /limit:\s*0\b/i.test(text) || /PerDay/i.test(text);
	let retryMs = 30_000;

	const retryAfter = headers?.get?.("retry-after");
	if (retryAfter) {
		const secs = Number.parseFloat(retryAfter);
		if (Number.isFinite(secs) && secs > 0) {
			retryMs = secs * 1000;
		}
	} else {
		let parsedSecs = null;
		try {
			const j = JSON.parse(text);
			for (const d of j?.error?.details || []) {
				if (typeof d?.retryDelay === "string") {
					const m = d.retryDelay.match(/([\d.]+)\s*s/i);
					if (m) {
						parsedSecs = Number.parseFloat(m[1]);
						break;
					}
				}
			}
		} catch {}
		if (parsedSecs === null) {
			const m = text.match(/Please retry in\s+([\d.]+)\s*s/i);
			if (m) parsedSecs = Number.parseFloat(m[1]);
		}
		if (Number.isFinite(parsedSecs) && parsedSecs > 0) {
			retryMs = parsedSecs * 1000;
		}
	}

	retryMs = Math.min(65_000, Math.max(10_000, Math.ceil(retryMs)));
	return { isHardQuota, retryMs };
}

function consumeSseLines(lines, state) {
	for (const line of lines) {
		const trimmed = line.trim();
		if (!trimmed.startsWith("data:")) continue;
		const payload = trimmed.slice(5).trim();
		if (!payload || payload === "[DONE]") continue;
		let frame;
		try {
			frame = JSON.parse(payload);
		} catch {
			continue;
		}
		for (const part of frame?.candidates?.[0]?.content?.parts || []) {
			if (part?.thought) continue;
			if (typeof part?.text === "string" && part.text.length > 0) {
				if (state.firstChunkSec === null) {
					state.firstChunkSec = state.elapsedSec();
				}
				state.rawText += part.text;
			}
		}
	}
}

async function runSingleSseAttempt(apiKey, model, contents, thinkingLevel, startedAt) {
	const endpoint = `https://generativelanguage.googleapis.com/v1beta/models/${model}:streamGenerateContent?alt=sse&key=${encodeURIComponent(apiKey)}`;
	const elapsedSec = () => Math.round((Date.now() - startedAt) / 1000);
	const generationConfig = {
		temperature: 0.1,
		responseMimeType: "application/json",
		maxOutputTokens: 32768,
	};
	if (thinkingLevel && /^gemini-[34]/i.test(model)) {
		generationConfig.thinkingConfig = { thinkingLevel };
	}

	for (let retry = 0; retry < 2; retry++) {
		const controller = new AbortController();
		let timedOutReason = null;
		let totalTimer = null;
		let stallTimer = null;

		const resetStall = () => {
			if (stallTimer) clearTimeout(stallTimer);
			stallTimer = setTimeout(() => {
				timedOutReason = "stream-stall";
				controller.abort();
			}, 90_000);
		};

		totalTimer = setTimeout(() => {
			timedOutReason = "total-timeout";
			controller.abort();
		}, 180_000);
		resetStall();

		let attempt;
		try {
			attempt = await fetch(endpoint, {
				method: "POST",
				headers: { "Content-Type": "application/json" },
				signal: controller.signal,
				body: JSON.stringify({ contents, generationConfig }),
			});
		} catch (fetchErr) {
			clearTimeout(totalTimer);
			clearTimeout(stallTimer);
			const isTimeout =
				Boolean(timedOutReason) ||
				fetchErr?.name === "TimeoutError" ||
				fetchErr?.name === "AbortError";
			if (!isTimeout && retry === 0) {
				await new Promise((r) => setTimeout(r, 3_000));
				continue;
			}
			return {
				kind: "transient",
				status: isTimeout ? "timeout" : "fetch",
				errText: timedOutReason || fetchErr.message,
				elapsedSec: elapsedSec(),
			};
		}

		try {
			if (!attempt.ok) {
				const errText = await attempt.text();
				const shortErr = errText.slice(0, 200);
				if (attempt.status === 404) {
					return { kind: "not_found", status: "404", errText: shortErr, elapsedSec: elapsedSec() };
				}
				if (attempt.status === 429) {
					const { isHardQuota, retryMs } = parseRateLimitInfo(errText, attempt.headers);
					return {
						kind: "rate_limit",
						status: "429",
						errText: shortErr,
						isHardQuota,
						retryMs,
						elapsedSec: elapsedSec(),
					};
				}
				if (attempt.status === 503) {
					return { kind: "transient", status: "503", errText: shortErr, elapsedSec: elapsedSec() };
				}
				return {
					kind: "fatal",
					status: String(attempt.status),
					errText: shortErr,
					fullErrText: errText,
					elapsedSec: elapsedSec(),
				};
			}

			resetStall();
			if (!attempt.body) {
				return { kind: "empty", elapsedSec: elapsedSec() };
			}

			const reader = attempt.body.getReader();
			const decoder = new TextDecoder("utf-8");
			let sseBuffer = "";
			const state = { rawText: "", firstChunkSec: null, elapsedSec };

			while (true) {
				const { done, value } = await reader.read();
				if (done) break;
				resetStall();
				sseBuffer += decoder.decode(value, { stream: true });
				const lines = sseBuffer.split(/\r?\n/);
				sseBuffer = lines.pop() ?? "";
				consumeSseLines(lines, state);
			}
			sseBuffer += decoder.decode();
			if (sseBuffer.trim()) {
				consumeSseLines(sseBuffer.split(/\r?\n/), state);
			}

			const trimmed = state.rawText.trim();
			if (!trimmed) {
				return { kind: "empty", elapsedSec: elapsedSec() };
			}
			return {
				kind: "ok",
				rawText: trimmed,
				firstChunkSec: state.firstChunkSec,
				elapsedSec: elapsedSec(),
			};
		} catch (streamErr) {
			const isTimeout =
				Boolean(timedOutReason) ||
				streamErr?.name === "TimeoutError" ||
				streamErr?.name === "AbortError";
			return {
				kind: "transient",
				status: isTimeout ? "timeout" : "fetch",
				errText: timedOutReason || streamErr.message,
				elapsedSec: elapsedSec(),
			};
		} finally {
			clearTimeout(totalTimer);
			clearTimeout(stallTimer);
		}
	}

	return { kind: "transient", status: "fetch", errText: "Network error", elapsedSec: elapsedSec() };
}

async function attemptSingleGeminiRequest(apiKey, model, contents, thinkingLevel = "low") {
	const startedAt = Date.now();
	const first = await runSingleSseAttempt(apiKey, model, contents, thinkingLevel, startedAt);
	if (
		first.kind === "fatal" &&
		first.status === "400" &&
		thinkingLevel &&
		/^gemini-[34]/i.test(model) &&
		/thinking/i.test(first.fullErrText || first.errText || "")
	) {
		console.log(`  [ai] ${model}: thinkingLevel not supported, retrying without thinkingConfig...`);
		return runSingleSseAttempt(apiKey, model, contents, null, startedAt);
	}
	return first;
}

async function callGemini(apiKeyOrKeys, contents, pinnedModel = null, thinkingLevel = "low") {
	const keys = Array.from(
		new Set(
			(Array.isArray(apiKeyOrKeys) ? apiKeyOrKeys : [apiKeyOrKeys])
				.map((k) => k?.trim())
				.filter(Boolean)
		)
	);
	if (keys.length === 0) {
		return { ok: false, reason: "no-api-key" };
	}

	const envModel = process.env.GEMINI_MODEL?.trim();
	let models;
	if (envModel) {
		models = [envModel];
	} else {
		const discovered = (await discoverGeminiModels(keys[0])) || DEFAULT_GEMINI_MODELS;
		const topModel = pinnedModel || preferredWorkingModel;
		models = topModel
			? [topModel, ...discovered.filter((m) => m !== topModel)]
			: discovered;
	}

	const candidates = [];
	for (let keyIdx = 0; keyIdx < keys.length; keyIdx++) {
		for (const model of models) {
			candidates.push({ keyIdx, model, tag: `${keyIdx}:${model}` });
		}
	}

	let lastErr = null;
	let lastStatus = "error";
	const attempts = [];

	const runCandidate = async (cand) => {
		console.log(`  [ai] Requesting ${cand.model} (key #${cand.keyIdx + 1})...`);
		const outcome = await attemptSingleGeminiRequest(
			keys[cand.keyIdx],
			cand.model,
			contents,
			thinkingLevel
		);
		if (outcome.kind === "ok") {
			console.log(
				`  [ai] ${cand.model} (key #${cand.keyIdx + 1}) -> 200 OK (first=${
					outcome.firstChunkSec ?? outcome.elapsedSec
				}s, total=${outcome.elapsedSec}s, ${outcome.rawText.length} chars)`
			);
			if (!pinnedModel) preferredWorkingModel = cand.model;
			modelCooldownUntil.delete(cand.tag);
			return { done: true, result: { ok: true, model: cand.model, rawText: outcome.rawText } };
		}
		if (outcome.kind === "empty") {
			console.log(`  [ai] ${cand.model} (key #${cand.keyIdx + 1}) -> empty response (${outcome.elapsedSec}s)`);
			return { done: true, result: { ok: false, reason: "empty-gemini-response" } };
		}
		lastStatus = outcome.status;
		lastErr = outcome.errText;
		attempts.push(`${cand.model}:${outcome.status}`);

		if (outcome.kind === "fatal") {
			console.log(`  [ai] ${cand.model} (key #${cand.keyIdx + 1}) -> ${outcome.status} (fatal, ${outcome.elapsedSec}s)`);
			return {
				done: true,
				result: {
					ok: false,
					reason: `gemini-http-${outcome.status} [${attempts.join(", ")}]: ${lastErr}`,
				},
			};
		}
		if (outcome.kind === "not_found") {
			console.log(`  [ai] ${cand.model} (key #${cand.keyIdx + 1}) -> 404 (disabled, ${outcome.elapsedSec}s)`);
			disabledModels.add(cand.tag);
		} else if (outcome.kind === "rate_limit") {
			console.log(
				`  [ai] ${cand.model} (key #${cand.keyIdx + 1}) -> 429 (${
					outcome.isHardQuota
						? `hard quota, disabled, ${outcome.elapsedSec}s`
						: `cooldown ${Math.round(outcome.retryMs / 1000)}s, ${outcome.elapsedSec}s`
				})`
			);
			if (outcome.isHardQuota) {
				disabledModels.add(cand.tag);
			} else {
				modelCooldownUntil.set(cand.tag, Date.now() + outcome.retryMs);
			}
		} else if (outcome.kind === "transient") {
			console.log(
				`  [ai] ${cand.model} (key #${cand.keyIdx + 1}) -> ${outcome.status} (cooldown 20s, ${outcome.elapsedSec}s)`
			);
			modelCooldownUntil.set(cand.tag, Date.now() + 20_000);
		}
		return { done: false };
	};

	// Pass 1: try every non-disabled model not currently in cooldown
	for (const cand of candidates) {
		if (disabledModels.has(cand.tag)) continue;
		if ((modelCooldownUntil.get(cand.tag) || 0) > Date.now()) continue;
		const step = await runCandidate(cand);
		if (step.done) return step.result;
	}

	// Pass 2: if all remaining candidates were rate-limited, sleep cleanly through cooldowns (prioritizing standard Flash/Pro models)
	const MAX_COOLDOWN_WAIT_MS = 130_000;
	let totalWaitedMs = 0;
	const retriedAfterCooldown = new Set();

	while (true) {
		const isStd = (id) => (/(?:^|-)(?:flash|pro)\b/i.test(id) ? 0 : 1);
		const cooling = candidates
			.filter(
				(c) =>
					!disabledModels.has(c.tag) &&
					!retriedAfterCooldown.has(c.tag) &&
					modelCooldownUntil.has(c.tag)
			)
			.sort(
				(a, b) =>
					isStd(a.model) - isStd(b.model) ||
					modelCooldownUntil.get(a.tag) - modelCooldownUntil.get(b.tag)
			);

		if (cooling.length === 0) break;

		const earliest = cooling[0];
		const earliestUntil = modelCooldownUntil.get(earliest.tag);
		const waitMs = Math.max(0, earliestUntil - Date.now()) + 2_000;
		if (totalWaitedMs + waitMs > MAX_COOLDOWN_WAIT_MS) break;

		console.log(
			`  [ai] Rate-limited across models; waiting ${Math.round(waitMs / 1000)}s before retrying ${earliest.model}...`
		);
		await new Promise((r) => setTimeout(r, waitMs));
		totalWaitedMs += waitMs;

		for (const cand of cooling) {
			if (disabledModels.has(cand.tag)) continue;
			if (retriedAfterCooldown.has(cand.tag)) continue;
			if ((modelCooldownUntil.get(cand.tag) || 0) > Date.now()) continue;
			retriedAfterCooldown.add(cand.tag);
			const step = await runCandidate(cand);
			if (step.done) return step.result;
		}
	}

	return {
		ok: false,
		reason: attempts.length
			? `gemini-http-${lastStatus} [${attempts.join(", ")}]: ${lastErr || ""}`
			: "gemini-no-available-model",
	};
}

function extractTouchedPathsFromDiff(diffText) {
	const out = new Set();
	for (const line of String(diffText || "").split(/\r?\n/)) {
		const m = line.match(/^\+\+\+\s+b\/(.+)$/);
		if (m && m[1] !== "/dev/null") {
			out.add(m[1].trim());
		}
	}
	return out;
}

function extractNewPathsFromDiff(diffText) {
	const out = new Set();
	let currentPath = null;
	for (const line of String(diffText || "").split(/\r?\n/)) {
		const hdr = line.match(/^diff --git a\/.+ b\/(.+)$/);
		if (hdr) {
			currentPath = hdr[1].trim();
			continue;
		}
		if (currentPath && /^new file mode\b/.test(line)) {
			out.add(currentPath);
		}
	}
	return out;
}

function applySurgicalEdits(crateDir, editsObj, backups) {
	const editErrors = [];
	let touched = false;
	if (!editsObj || typeof editsObj !== "object" || Array.isArray(editsObj)) {
		return { touched, editErrors };
	}

	for (const [rawRel, editList] of Object.entries(editsObj)) {
		if (!Array.isArray(editList) || editList.length === 0) continue;
		const resolved = resolveSafeCrateRelPath(crateDir, rawRel);
		if (!resolved) continue;
		if (!fs.existsSync(resolved.abs)) {
			editErrors.push(
				`Cannot apply edits to missing file ${resolved.relPath} (use "files" to create new files)`
			);
			continue;
		}

		const rawText = fs.readFileSync(resolved.abs, "utf8");
		if (!backups.has(resolved.abs)) {
			backups.set(resolved.abs, rawText);
		}

		const eol = rawText.includes("\r\n") ? "\r\n" : "\n";
		let text = rawText.replace(/\r\n/g, "\n");
		let fileModified = false;

		for (const item of editList) {
			const target = item?.target;
			const replacement = item?.replacement;
			if (typeof target !== "string" || target.length === 0 || typeof replacement !== "string") {
				editErrors.push(
					`Invalid edit entry on ${resolved.relPath}: requires non-empty string target and string replacement`
				);
				continue;
			}
			const normTarget = target.replace(/\r\n/g, "\n");
			const normReplacement = replacement.replace(/\r\n/g, "\n");
			const firstIdx = text.indexOf(normTarget);

			if (firstIdx !== -1) {
				if (text.indexOf(normTarget, firstIdx + 1) !== -1) {
					editErrors.push(
						`Edit target matched multiple times in ${resolved.relPath}; include more surrounding context or return full file under "files": ${JSON.stringify(target.slice(0, 120))}`
					);
					continue;
				}
				text =
					text.slice(0, firstIdx) +
					normReplacement +
					text.slice(firstIdx + normTarget.length);
				fileModified = true;
				touched = true;
				continue;
			}

			// Fallback: line-by-line trimmed match (tolerates tab/space indentation mismatch)
			const fileLines = text.split("\n");
			const targetLines = normTarget.split("\n");
			if (
				targetLines.length > 0 &&
				targetLines.some((l) => l.trim().length > 0) &&
				fileLines.length >= targetLines.length
			) {
				const matches = [];
				for (let i = 0; i <= fileLines.length - targetLines.length; i++) {
					let allMatch = true;
					for (let k = 0; k < targetLines.length; k++) {
						if (fileLines[i + k].trim() !== targetLines[k].trim()) {
							allMatch = false;
							break;
						}
					}
					if (allMatch) matches.push(i);
				}
				if (matches.length === 1) {
					const replLines = normReplacement.split("\n");
					fileLines.splice(matches[0], targetLines.length, ...replLines);
					text = fileLines.join("\n");
					fileModified = true;
					touched = true;
					continue;
				}
				if (matches.length > 1) {
					editErrors.push(
						`Edit target matched multiple times in ${resolved.relPath}; include more surrounding context or return full file under "files": ${JSON.stringify(target.slice(0, 120))}`
					);
					continue;
				}
			}

			editErrors.push(
				`Edit target not found in ${resolved.relPath}; verify exact text or return full file under "files": ${JSON.stringify(target.slice(0, 120))}`
			);
		}

		if (fileModified) {
			const out = eol === "\r\n" ? text.replace(/\n/g, "\r\n") : text;
			fs.writeFileSync(resolved.abs, out, "utf8");
		}
	}

	return { touched, editErrors };
}

function collectRustTestNames(crateDir) {
	const rustFiles = collectFilesMap(path.join(crateDir, "src"), (name) =>
		name.toLowerCase().endsWith(".rs")
	);
	const names = new Set();
	for (const [rel, code] of Object.entries(rustFiles)) {
		const lines = code.replace(/\r\n/g, "\n").split("\n");
		let awaitingTestFn = false;
		for (const rawLine of lines) {
			const line = rawLine.trim();
			if (!line || line.startsWith("//")) continue;
			if (/^#\[\s*(?:core::prelude::\w+::|std::)?test\s*\]/.test(line)) {
				awaitingTestFn = true;
				continue;
			}
			if (awaitingTestFn) {
				if (line.startsWith("#[")) continue;
				const m = line.match(/^(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+([A-Za-z_][A-Za-z0-9_]*)\b/);
				if (m) {
					names.add(`${rel}::${m[1]}`);
				}
				awaitingTestFn = false;
			}
		}
	}
	return names;
}

async function applyGeminiPort(entry, crateDir, mihonDir, options = {}) {
	const { mihonDiff = "", mihonDiffStat = "", aidokuDiff = "", forced = false } =
		typeof options === "string" ? { mihonDiff: options } : options;
	const apiKeys = [process.env.GEMINI_API_KEY, process.env.GEMINI_API_KEY_BACKUP]
		.map((k) => k?.trim())
		.filter(Boolean);
	if (apiKeys.length === 0) {
		return { applied: false, reason: "no-api-key" };
	}

	const allMihonFiles =
		mihonDir && fs.existsSync(mihonDir) ? collectMihonFiles(mihonDir) : {};
	if (!forced && !mihonDiff.trim() && !aidokuDiff.trim() && Object.keys(allMihonFiles).length === 0) {
		return { applied: false, reason: "empty-diff" };
	}

	let selectedMihonFiles = allMihonFiles;
	if (!forced && mihonDiff.trim().length > 0 && mihonDiff.length <= 25_000) {
		const touched = extractTouchedPathsFromDiff(mihonDiff);
		const newPaths = extractNewPathsFromDiff(mihonDiff);
		const filtered = {};
		for (const [rel, content] of Object.entries(allMihonFiles)) {
			const fullRel = `${entry.mihonPath}/${rel}`;
			if (newPaths.has(fullRel) || newPaths.has(rel)) {
				continue;
			}
			if (touched.has(fullRel) || touched.has(rel)) {
				filtered[rel] = content;
			}
		}
		if (Object.keys(filtered).length > 0 || newPaths.size > 0) {
			selectedMihonFiles = filtered;
		}
	}

	const combinedDiff = `${mihonDiff}\n${aidokuDiff}`;
	const touchesFilters = /filter|genre/i.test(combinedDiff);
	const touchesSettings =
		/preference|setting|mirror|domain|baseurl|switch|listpreference|edittext/i.test(combinedDiff);
	const touchesWebViewJs =
		/document\.|window\.|queryselector|harvest|chapter_pages|__next_data__/i.test(
			combinedDiff
		);
	const touchesDescrambler = /descrambl|scrambl|canvas|tile|grid|shuffle/i.test(combinedDiff);

	const currentFiles = collectCrateFiles(crateDir);
	const filesBlock = Object.entries(currentFiles)
		.map(([rel, content]) => {
			if (!forced) {
				if (rel === "res/filters.json" && content.length > 4_000 && !touchesFilters) {
					return `### ${rel}\n_Omitted (${content.length} chars) — unchanged in this diff_`;
				}
				if (rel === "res/settings.json" && content.length > 4_000 && !touchesSettings) {
					return `### ${rel}\n_Omitted (${content.length} chars) — unchanged in this diff_`;
				}
				if (rel.startsWith("assets/") && rel.endsWith(".js") && !touchesWebViewJs) {
					return `### ${rel}\n_Omitted (${content.length} chars) — unchanged in this diff_`;
				}
				if (rel === "src/descrambler.rs" && !touchesDescrambler) {
					return `### ${rel}\n_Omitted (${content.length} chars) — unchanged in this diff_`;
				}
			}
			const clipped =
				content.length > MAX_CRATE_FILE_CHARS
					? `${content.slice(0, MAX_CRATE_FILE_CHARS)}\n/* ... truncated ... */`
					: content;
			return `### ${rel}\n\`\`\`\n${clipped}\n\`\`\``;
		})
		.join("\n\n");

	const smallDiffMode = !forced && mihonDiff.trim().length > 0 && mihonDiff.length <= 25_000;
	const mihonMaxChars = smallDiffMode ? 35_000 : MAX_MIHON_FILES_CHARS;
	const mihonBlock = Object.keys(selectedMihonFiles).length
		? `Mihon source files (${entry.mihonPath}):\n${formatMihonFilesBlock(selectedMihonFiles, mihonMaxChars, smallDiffMode)}`
		: "";
	const diffSections = [];
	if (mihonDiff.trim()) {
		if (mihonDiff.length > 40_000) {
			diffSections.push(
				`Upstream Mihon git diff --stat for ${entry.mihonPath} (full diff was ${mihonDiff.length} chars; rely on the complete current Mihon source files below):\n\`\`\`\n${mihonDiffStat || mihonDiff.slice(0, 8000)}\n\`\`\``
			);
		} else {
			diffSections.push(
				`Upstream Mihon git diff for ${entry.mihonPath}:\n\`\`\`diff\n${mihonDiff.slice(0, MAX_DIFF_CHARS)}\n\`\`\``
			);
		}
	}
	if (aidokuDiff.trim()) {
		diffSections.push(
			`Upstream Aidoku-Community git diff for sources/${entry.id}:\n\`\`\`diff\n${aidokuDiff.slice(0, MAX_AIDOKU_DIFF_CHARS)}\n\`\`\``
		);
	}
	if (diffSections.length === 0) {
		diffSections.push(
			`Forced sync requested against current upstream HEAD (${entry.mihonPath || entry.id}); compare upstream sources with the current Aidoku crate.`
		);
	}

	const preserveNotesBlock =
		Array.isArray(entry.preserveNotes) && entry.preserveNotes.length > 0
			? `\nCRITICAL LOCAL FIXES TO PRESERVE (DO NOT REVERT):\n${entry.preserveNotes.map((n) => `- ${n}`).join("\n")}\n`
			: "";

	const prompt = `You are porting upstream extension updates (${entry.mihonPath || entry.id}) to an existing Aidoku Rust (aidoku v0.3.0 / #![no_std], Rust edition 2024) extension crate "${entry.id}" (minAppVersion: "${entry.minAppVersion || "0.7.1"}").

${diffSections.join("\n\n")}

${mihonBlock}

Current Aidoku crate files:
${filesBlock}
${preserveNotesBlock}
Aidoku compatibility & Rust constraints (CRITICAL):
- Target is #![no_std] Rust edition 2024 (use aidoku::alloc::{...}; import aidoku::alloc::string::ToString when calling .to_string()).
- aidoku::AidokuError derives Debug ONLY and does NOT implement Display or ToString! Always format it with \`format!("{e:?}")\`, NEVER \`e.to_string()\`.
- aidoku::imports::js::JsContext::new() and ctx.eval(&str) ARE available on Aidoku 0.8.4.
- If minAppVersion < 0.9.0: NEVER combine DynamicSettings with LoginSetting / "type":"login" (Postcard ABI breaks Settings on Aidoku 0.8.4), and NEVER call 0.9.0-only WebView methods (eval_async, add_user_script, set_rule_list, get_cookies, delete_cookie, delete_all_cookies); use WebView::new(), load(), and eval() polling.
- Never alter res/source.json (the sync script bumps version and syncs URLs separately).
- NEVER delete, weaken, or comment out existing #[test] unit tests to make cargo test pass. If an existing test fails, you reverted a protected local fix — keep the local fix instead.

Settings, Filters & Porting policy:
- Port ANY new or changed Mihon preferences (setupPreferenceScreen, SwitchPreferenceCompat, ListPreference, EditTextPreference, MultiSelectListPreference) and upstream Aidoku-Community settings into res/settings.json + src/settings.rs / src/lib.rs, while preserving existing setting keys and defaults for backward compatibility.
- Port ANY new or changed filters into res/filters.json + filter handling in Rust.
- Allowed res/settings.json item types: group, switch, select, multi-select, text, stepper, login, button, link, segment, page, editable-list, picker (keep values and titles arrays equal length).
- Allowed res/filters.json item types: text, sort, check, select, multi-select, note, genre, group, range (keep options and ids arrays equal length).
- Selector safety: when porting CSS selectors (such as \`script[src*='/dist/main-']\`) into Rust substring searches, always verify exact tag/extension (e.g. \`.js\` vs \`.css\`) so another asset cannot shadow the target; never assume a fallback will hide a broken primary path.
- Preserve existing working crate features (mirror switcher, settings, custom descramblers, WebView fallback) while integrating upstream API endpoints, request signing, decryption, headers, filters, and fallback hosts.
- NEVER invent, guess, or rename API endpoints, query parameters, or serde JSON field names that are NOT explicitly changed in the upstream diff (for example, never alter \`/top-titles\` or \`latestChapter\` unless the upstream diff literally changes that exact endpoint/field). If the upstream diff only refactors Kotlin/Android boilerplate (\`Core\` source models, \`SManga.Status\` / \`SChapter\` property renames, \`OkHttp Request.Builder\`, \`Vendor extensions-lib\`, \`Qualify references\`), return \`{ "needsUpdate": false, ... }\`!
- Do NOT skip meaningful upstream improvements or API rewrites just because a WebView fallback already exists.
- Return \`{ "needsUpdate": false, "summary": "brief reason", "files": {} }\` ONLY if the upstream changes are strictly Android UI/Gradle boilerplate or already fully implemented with equivalent functionality in the current crate.
- Otherwise return ONLY valid JSON with:
  - "edits": preferred for modifying existing files — map of relative path (\`src/...\`, \`res/...\`, \`assets/...\`) to an array of \`{ "target": "exact unique snippet from current file", "replacement": "updated snippet" }\` replacements (much faster and less error-prone than rewriting whole files!).
  - "files": map of relative path to COMPLETE file content ONLY for newly created files or small files (< 3KB) / full rewrites (never include res/source.json).
  - "deleteFiles": optional array of obsolete relative paths to delete.
  Format:
  { "needsUpdate": true, "summary": "what changed", "edits": { "src/site_key.rs": [{ "target": "...", "replacement": "..." }] }, "files": {}, "deleteFiles": [] }`;

	console.log(
		`  [ai] ${entry.id}: prompt ~${Math.round(prompt.length / 1024)}KB (diff=${Math.round((mihonDiff.length + aidokuDiff.length) / 1024)}KB, mihonFiles=${Object.keys(selectedMihonFiles).length})`
	);

	const contents = [{ role: "user", parts: [{ text: prompt }] }];
	const backups = new Map();
	const initialTestNames = collectRustTestNames(crateDir);
	let pinnedModel = null;
	let finalSummary = "Gemini auto-ported changes";

	try {
		for (let attempt = 0; attempt < MAX_COMPILE_ATTEMPTS; attempt++) {
			const res = await callGemini(
				apiKeys,
				contents,
				pinnedModel,
				attempt === 0 ? "low" : "medium"
			);
			if (!res.ok) {
				restoreBackups(backups);
				return { applied: false, reason: res.reason };
			}
			pinnedModel = res.model;

			let parsed;
			try {
				parsed = parseGeminiJson(res.rawText);
			} catch {
				restoreBackups(backups);
				return { applied: false, reason: "invalid-gemini-json" };
			}

			if (attempt === 0 && !parsed?.needsUpdate) {
				return { applied: false, reason: parsed?.summary || "no-rust-changes-needed" };
			}

			if (parsed?.summary) {
				finalSummary = String(parsed.summary);
			}

			let touchedThisTurn = false;
			const { touched: editedThisTurn, editErrors } = applySurgicalEdits(
				crateDir,
				parsed?.edits,
				backups
			);
			if (editedThisTurn) touchedThisTurn = true;

			if (parsed?.files && typeof parsed.files === "object") {
				for (const [rawRel, newContent] of Object.entries(parsed.files)) {
					if (typeof newContent !== "string") continue;
					const resolved = resolveSafeCrateRelPath(crateDir, rawRel);
					if (!resolved) continue;
					if (!backups.has(resolved.abs)) {
						backups.set(
							resolved.abs,
							fs.existsSync(resolved.abs) ? fs.readFileSync(resolved.abs, "utf8") : null
						);
					}
					fs.mkdirSync(path.dirname(resolved.abs), { recursive: true });
					fs.writeFileSync(resolved.abs, newContent, "utf8");
					touchedThisTurn = true;
				}
			}

			if (Array.isArray(parsed?.deleteFiles)) {
				for (const rawRel of parsed.deleteFiles) {
					const resolved = resolveSafeCrateRelPath(crateDir, rawRel);
					if (!resolved || !fs.existsSync(resolved.abs)) continue;
					if (!backups.has(resolved.abs)) {
						backups.set(resolved.abs, fs.readFileSync(resolved.abs, "utf8"));
					}
					fs.rmSync(resolved.abs, { force: true });
					touchedThisTurn = true;
				}
			}

			if (editErrors.length === 0 && (backups.size === 0 || (attempt > 0 && !touchedThisTurn))) {
				restoreBackups(backups);
				return { applied: false, reason: "no-applicable-files" };
			}

			const checkErrors = [...editErrors];
			if (editErrors.length === 0) {
				const currentTestNames = collectRustTestNames(crateDir);
				const missingTests = [...initialTestNames].filter((t) => !currentTestNames.has(t));
				if (missingTests.length > 0) {
					checkErrors.push(
						`Regression guard: existing #[test] function(s) were removed or disabled: ${missingTests.join(", ")}. Restore them AND preserve the local fix they test instead of deleting tests.`
					);
				}

				const compat = checkAidoku084Compat(entry, crateDir);
				if (!compat.ok) {
					checkErrors.push(...compat.errors);
				}

				try {
					execFileSync("cargo", ["check", "--target", "wasm32-unknown-unknown"], {
						cwd: crateDir,
						encoding: "utf8",
						stdio: ["ignore", "pipe", "pipe"],
					});
				} catch (compileErr) {
					if (compileErr?.code !== "ENOENT") {
						const stderr = String(compileErr.stderr || compileErr.message || "");
						checkErrors.push(stderr);
					}
				}
			}

			if (checkErrors.length === 0 && process.platform === "linux" && hasStandardRustTests(crateDir)) {
				try {
					execFileSync("cargo", ["test", "--lib", "--target", "x86_64-unknown-linux-gnu"], {
						cwd: crateDir,
						encoding: "utf8",
						stdio: ["ignore", "pipe", "pipe"],
					});
				} catch (testErr) {
					if (testErr?.code !== "ENOENT") {
						checkErrors.push(
							`cargo test failed:\n${String(testErr.stdout || "")}\n${String(testErr.stderr || testErr.message || "")}`
						);
					}
				}
			}

			if (checkErrors.length === 0) {
				const pkgPath = path.join(crateDir, "package.aix");
				try {
					execFileSync("aidoku", ["package"], {
						cwd: crateDir,
						encoding: "utf8",
						stdio: ["ignore", "pipe", "pipe"],
					});
					execFileSync(
						process.execPath,
						[path.join(__dirname, "verify-packages.mjs"), pkgPath],
						{
							cwd: ROOT_DIR,
							encoding: "utf8",
							stdio: ["ignore", "pipe", "pipe"],
						}
					);
				} catch (aidokuErr) {
					if (aidokuErr?.code !== "ENOENT") {
						checkErrors.push(
							`aidoku package/verify failed:\n${String(aidokuErr.stdout || "")}\n${String(aidokuErr.stderr || aidokuErr.message || "")}`
						);
					}
				} finally {
					fs.rmSync(pkgPath, { force: true });
				}
			}

			if (checkErrors.length === 0) {
				const smoke = await runSmokeTest(entry.id, crateDir);
				if (smoke.warnings.length > 0) {
					console.log(`  [smoke] ${entry.id} warning: ${smoke.warnings.join("; ")}`);
				}
				if (!smoke.ok) {
					checkErrors.push(
						`Live smoke test failed for ${entry.id}:\n${smoke.errors.join("\n")}`
					);
				} else if (!smoke.skipped) {
					console.log(`  [smoke] ${entry.id}: live HTTP checks passed`);
				}
			}

			if (checkErrors.length === 0) {
				return { applied: true, summary: `${finalSummary} [${pinnedModel}]` };
			}

			const errorText = checkErrors.join("\n\n").slice(0, MAX_ERROR_CHARS);
			console.log(
				`  [ai] ${entry.id}: attempt ${attempt + 1}/${MAX_COMPILE_ATTEMPTS} failed check (${pinnedModel}); ` +
					(attempt + 1 < MAX_COMPILE_ATTEMPTS ? "requesting fix..." : "rolling back.")
			);

			if (attempt + 1 < MAX_COMPILE_ATTEMPTS) {
				const editHint =
					editErrors.length > 0
						? ' For any file where an edit target was not found or matched multiple times, return the COMPLETE updated file content under "files" instead of "edits".'
						: "";
				contents.push({ role: "model", parts: [{ text: res.rawText }] });
				contents.push({
					role: "user",
					parts: [
						{
							text:
								`Your previous output failed verification/compilation:\n\`\`\`\n${errorText}\n\`\`\`\n` +
								`Fix ALL errors above and return ONLY valid JSON in the format \`{ "needsUpdate": true, "summary": "...", "edits": { "src/...": [{ "target": "...", "replacement": "..." }] }, "files": {} }\` containing ONLY the fixes.${editHint}`,
						},
					],
				});
				continue;
			}

			restoreBackups(backups);
			return {
				applied: false,
				reason: `compile-check-failed: ${errorText.slice(0, 300)}`,
			};
		}

		restoreBackups(backups);
		return { applied: false, reason: "compile-check-failed: exceeded attempts" };
	} catch (err) {
		restoreBackups(backups);
		return { applied: false, reason: err.message };
	}
}

function bumpCrateVersion(crateDir, entry) {
	const sourceJsonPath = path.join(crateDir, "res", "source.json");
	const srcManifest = readJson(sourceJsonPath);
	const currentVersion = Number(srcManifest?.info?.version ?? entry.version ?? 1);
	const nextVersion = currentVersion + 1;
	srcManifest.info.version = nextVersion;
	writeJson(sourceJsonPath, srcManifest);

	entry.version = nextVersion;
	entry.baseURL =
		srcManifest.info.url ||
		(Array.isArray(srcManifest.info.urls) ? srcManifest.info.urls[0] : entry.baseURL);
	entry.packageFile = `${entry.id}-v${nextVersion}.aix`;
	entry.iconFile = `${entry.id}-v${nextVersion}.png`;
	return nextVersion;
}

function writeStepSummary(lines, initCommits) {
	const summaryPath = process.env.GITHUB_STEP_SUMMARY;
	if (!summaryPath) return;
	const items =
		lines.length > 0
			? lines.map((line) => `- ${line}`)
			: [initCommits ? "- Initialized upstream commit SHAs." : "- All watched extensions are up to date."];
	const md = `## Upstream Sync Summary\n\n${items.join("\n")}\n\n`;
	fs.appendFileSync(summaryPath, md, "utf8");
}

async function main() {
	const args = process.argv.slice(2);
	const initCommits = args.includes("--init-commits");
	const dryRun = args.includes("--dry-run");
	const includeAll = args.includes("--all");
	const force = args.includes("--force");
	const idIdx = args.indexOf("--id");
	const rawTargetId = idIdx !== -1 ? args[idIdx + 1]?.trim() || "" : "";
	const targetId = rawTargetId.replace(/^id\s*:\s*/i, "").trim() || null;

	if (force && !targetId) {
		throw new Error("--force requires --id <extension-id> to avoid burning API quota on all extensions.");
	}

	if (!fs.existsSync(EXTENSIONS_FILE)) {
		throw new Error("extensions.json not found");
	}

	const registry = readJson(EXTENSIONS_FILE);
	const allSources = registry.sources || [];
	let watchedSources;
	if (targetId) {
		const needle = targetId.toLowerCase();
		const exact = allSources.filter((entry) => entry.id.toLowerCase() === needle);
		watchedSources =
			exact.length > 0
				? exact
				: allSources.filter(
						(entry) =>
							(entry.name || "").toLowerCase() === needle ||
							entry.id.split(".").slice(1).join(".").toLowerCase() === needle
					);
	} else {
		watchedSources = allSources.filter((entry) =>
			includeAll || initCommits ? true : entry.autoSync === true
		);
	}

	if (targetId && watchedSources.length === 0) {
		throw new Error(`No extension found matching --id "${rawTargetId}"`);
	}

	console.log(
		`Checking ${watchedSources.length} of ${registry.sources.length} extension(s)` +
			(force ? " [force]" : "") +
			(dryRun ? " [dry-run]" : "") +
			"..."
	);

	const mihonPaths = Array.from(
		new Set(watchedSources.map((s) => s.mihonPath).filter(Boolean))
	);
	const aidokuPaths = Array.from(
		new Set(
			watchedSources
				.filter((s) => !s.customRust && s.id)
				.map((s) => `sources/${s.id}`)
		)
	);

	const keiyoushiRepo = findOrCloneRepo(
		"keiyoushi",
		"keiyoushi",
		MIHON_REPO,
		"main",
		mihonPaths,
		initCommits
	);
	const aidokuRepo = findOrCloneRepo(
		"aidoku-community-main",
		"aidoku-community-main",
		AIDOKU_REPO,
		"main",
		[...aidokuPaths, "templates/mangabox", "templates/madara"],
		initCommits
	);

	let registryDirty = false;
	const summaryLines = [];
	let aiExtensionsAttempted = 0;

	for (const entry of watchedSources) {
		const crateDir = path.join(ROOT_DIR, entry.aidokuPath);
		const aidokuSourceRel = `sources/${entry.id}`;
		const aidokuExists =
			!entry.customRust &&
			fs.existsSync(path.join(aidokuRepo, "sources", entry.id, "Cargo.toml"));

		const latestMihon = entry.mihonPath
			? getLatestCommitForPath(keiyoushiRepo, entry.mihonPath)
			: null;
		const latestAidoku = aidokuExists
			? getLatestCommitForPath(aidokuRepo, aidokuSourceRel)
			: null;

		if (initCommits) {
			if (entry.lastMihonCommit !== latestMihon) {
				entry.lastMihonCommit = latestMihon;
				registryDirty = true;
			}
			if (latestAidoku && entry.lastAidokuCommit !== latestAidoku) {
				entry.lastAidokuCommit = latestAidoku;
				registryDirty = true;
			}
			continue;
		}

		if (!entry.mihonPath && !aidokuExists) continue;

		const mihonChanged = entry.mihonPath
			? getChangedFilesBetween(
					keiyoushiRepo,
					entry.lastMihonCommit,
					latestMihon,
					entry.mihonPath
				)
			: [];
		const aidokuChanged =
			aidokuExists && entry.lastAidokuCommit
				? getChangedFilesBetween(
						aidokuRepo,
						entry.lastAidokuCommit,
						latestAidoku,
						aidokuSourceRel
					)
				: [];

		if (mihonChanged.length === 0 && aidokuChanged.length === 0 && !force) {
			if (latestMihon && entry.lastMihonCommit !== latestMihon) {
				entry.lastMihonCommit = latestMihon;
				registryDirty = true;
			}
			if (latestAidoku && entry.lastAidokuCommit !== latestAidoku) {
				entry.lastAidokuCommit = latestAidoku;
				registryDirty = true;
			}
			continue;
		}

		if (mihonChanged.length > 0 || aidokuChanged.length > 0) {
			const parts = [];
			if (mihonChanged.length > 0) parts.push(`Mihon: ${mihonChanged.length} file(s)`);
			if (aidokuChanged.length > 0) parts.push(`Aidoku: ${aidokuChanged.length} file(s)`);
			console.log(`[update] ${entry.id}: changed ${parts.join(", ")}`);
		} else {
			console.log(
				`[force] ${entry.id}: Running forced AI sync against upstream HEAD (${latestMihon?.slice(0, 7) || latestAidoku?.slice(0, 7)})`
			);
		}

		const mihonDir = entry.mihonPath ? path.join(keiyoushiRepo, entry.mihonPath) : null;
		const info =
			mihonDir && fs.existsSync(mihonDir)
				? parseMihonExtension(mihonDir, entry.mihonPath)
				: null;

		if (dryRun) {
			const allChanged = [...mihonChanged, ...aidokuChanged];
			summaryLines.push(
				allChanged.length > 0
					? `${entry.id}: would sync ${allChanged.join(", ")}`
					: `${entry.id}: would force-sync full upstream sources (${latestMihon?.slice(0, 7) || latestAidoku?.slice(0, 7)})`
			);
			continue;
		}

		let urlUpdated = false;
		if (mihonChanged.length > 0 && info) {
			fs.writeFileSync(path.join(crateDir, "MIHON_SOURCE.md"), renderMihonDoc(info), "utf8");
			urlUpdated = syncBaseUrls(crateDir, info);
		} else if (force && info) {
			fs.writeFileSync(path.join(crateDir, "MIHON_SOURCE.md"), renderMihonDoc(info), "utf8");
			urlUpdated = syncBaseUrls(crateDir, info);
		}

		let aiResult = { applied: false, reason: "no-code-or-config-diff" };
		const hasMihonCode = mihonChanged.some((f) => /\.(kt|js)$/i.test(f));
		const hasAidokuCode = aidokuChanged.some((f) => /\.(rs|json|js)$/i.test(f));
		if (hasMihonCode || hasAidokuCode || force) {
			let mihonDiff = "";
			let mihonDiffStat = "";
			if (entry.lastMihonCommit && latestMihon && entry.lastMihonCommit !== latestMihon) {
				try {
					mihonDiff = runGit(
						[
							"diff",
							entry.lastMihonCommit,
							latestMihon,
							"--",
							entry.mihonPath,
							":(exclude)*.properties",
							":(exclude)*/i18n/*",
						],
						keiyoushiRepo
					);
				} catch {
					mihonDiff = "";
				}
				try {
					mihonDiffStat = runGit(
						["diff", "--stat", entry.lastMihonCommit, latestMihon, "--", entry.mihonPath],
						keiyoushiRepo
					);
				} catch {
					mihonDiffStat = "";
				}
			}
			let aidokuDiff = "";
			if (
				aidokuExists &&
				entry.lastAidokuCommit &&
				latestAidoku &&
				entry.lastAidokuCommit !== latestAidoku
			) {
				try {
					aidokuDiff = runGit(
						["diff", entry.lastAidokuCommit, latestAidoku, "--", aidokuSourceRel],
						aidokuRepo
					);
				} catch {
					aidokuDiff = "";
				}
			}
			if (
				aiExtensionsAttempted > 0 &&
				(process.env.GEMINI_API_KEY?.trim() || process.env.GEMINI_API_KEY_BACKUP?.trim())
			) {
				console.log("  [ai] Pausing 15s between extensions to stay within Gemini rate limits...");
				await new Promise((r) => setTimeout(r, 15_000));
			}
			aiExtensionsAttempted++;
			aiResult = await applyGeminiPort(entry, crateDir, mihonDir, {
				mihonDiff,
				mihonDiffStat,
				aidokuDiff,
				forced: force,
			});
			console.log(`  [ai] ${entry.id}: applied=${aiResult.applied} (${aiResult.summary || aiResult.reason})`);
		}

		if (urlUpdated || aiResult.applied) {
			const newVer = bumpCrateVersion(crateDir, entry);
			summaryLines.push(
				`${entry.id} -> v${newVer} (${aiResult.applied ? aiResult.summary : "URL/mirror synced"})`
			);
		} else {
			summaryLines.push(
				`${entry.id}: updated reference metadata only (${aiResult.reason})`
			);
		}

		const holdCommit =
			!aiResult.applied &&
			/^(gemini-|empty-gemini-response|invalid-gemini-json|compile-check-failed|no-applicable-files)/.test(
				aiResult.reason || ""
			);

		if (!holdCommit) {
			entry.lastMihonCommit = latestMihon;
			if (latestAidoku) entry.lastAidokuCommit = latestAidoku;
			registryDirty = true;
		}
	}

	if (registryDirty && !dryRun) {
		writeJson(EXTENSIONS_FILE, registry);
		console.log("Updated extensions.json");
	}

	if (summaryLines.length > 0) {
		console.log("Sync summary:\n - " + summaryLines.join("\n - "));
	} else {
		console.log(initCommits ? "Initialized upstream commit SHAs." : "All watched extensions are up to date.");
	}

	writeStepSummary(summaryLines, initCommits);
}

main().catch((err) => {
	console.error(err);
	process.exit(1);
});
