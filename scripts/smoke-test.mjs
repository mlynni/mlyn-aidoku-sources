#!/usr/bin/env node
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const ROOT_DIR = path.resolve(__dirname, "..");

const DEFAULT_TIMEOUT_MS = 12_000;
const FALLBACK_UA =
	"Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1";

function readIfExists(filePath) {
	return fs.existsSync(filePath) ? fs.readFileSync(filePath, "utf8") : "";
}

function extractConstString(code, constName) {
	const re = new RegExp(`(?:pub\\s+)?const\\s+${constName}\\s*:\\s*&str\\s*=\\s*"([^"]+)"`);
	return code.match(re)?.[1] ?? null;
}

function isSoftNetworkError(err) {
	if (!err) return false;
	const name = err.name || "";
	const msg = String(err.message || err);
	return (
		name === "AbortError" ||
		name === "TimeoutError" ||
		/fetch failed|ECONNRESET|ETIMEDOUT|ENOTFOUND|EAI_AGAIN|UND_ERR_/i.test(msg)
	);
}

async function timedFetch(url, options = {}) {
	const controller = new AbortController();
	const timer = setTimeout(() => controller.abort(), DEFAULT_TIMEOUT_MS);
	try {
		return await fetch(url, { ...options, signal: controller.signal });
	} finally {
		clearTimeout(timer);
	}
}

async function smokeAtsumaru(crateDir) {
	const errors = [];
	const warnings = [];
	const apiRs = readIfExists(path.join(crateDir, "src", "api.rs"));
	if (!apiRs) {
		return { ok: false, hard: true, errors: ["Missing src/api.rs"], warnings };
	}

	let userAgent = extractConstString(apiRs, "USER_AGENT");
	if (!userAgent) {
		if (/AtsuAndroid|LazyUserAgent/.test(apiRs)) {
			const appVer = extractConstString(apiRs, "APP_VERSION") || "1.0.66";
			userAgent = `AtsuAndroid/${appVer} (Google Pixel 9; Android 16)`;
		} else {
			userAgent = FALLBACK_UA;
		}
	}

	const headers = {
		Accept: "application/json",
		"User-Agent": userAgent,
	};
	const refMatch = apiRs.match(/\.header\(\s*"Referer"\s*,\s*"([^"]+)"\s*\)/);
	if (refMatch) {
		headers.Referer = refMatch[1];
	}

	// 1. Popular feed check (catches Cloudflare 403 immediately)
	const popUrl =
		"https://atsu.moe/api/home2/popular?timeframe=daily&offset=0&limit=3&mediums=Comic&contentRatings=Safe,Suggestive";
	let popJson = null;
	try {
		const res = await timedFetch(popUrl, { headers });
		if (res.status >= 400 && res.status < 500) {
			errors.push(
				`GET ${popUrl} returned HTTP ${res.status} with User-Agent="${userAgent}"` +
					(headers.Referer ? ` Referer="${headers.Referer}"` : " (no Referer)")
			);
			return { ok: false, hard: true, errors, warnings };
		}
		if (res.status >= 500) {
			warnings.push(`GET ${popUrl} returned transient HTTP ${res.status}`);
		} else {
			popJson = await res.json().catch(() => null);
			if (!popJson || !Array.isArray(popJson.items) || popJson.items.length === 0) {
				errors.push(`GET ${popUrl} returned HTTP ${res.status} with invalid/empty items`);
			}
		}
	} catch (err) {
		if (isSoftNetworkError(err)) {
			warnings.push(`GET ${popUrl} network error: ${err.message}`);
		} else {
			errors.push(`GET ${popUrl} error: ${err.message}`);
		}
	}

	// 2. Manhwa search check (catches Manhwa/Manwha regression)
	const searchUrl =
		"https://atsu.moe/collections/manga/documents/search?q=*&query_by=title&filter_by=type:=[%60Manhwa%60]&per_page=1";
	try {
		const res = await timedFetch(searchUrl, { headers });
		if (res.status >= 400 && res.status < 500) {
			errors.push(`GET ${searchUrl} returned HTTP ${res.status}`);
		} else if (res.status >= 500) {
			warnings.push(`GET ${searchUrl} returned transient HTTP ${res.status}`);
		} else {
			const data = await res.json().catch(() => null);
			if (!data || typeof data.found !== "number" || data.found === 0) {
				errors.push(`GET ${searchUrl} returned invalid/empty results (found=${data?.found})`);
			}
		}
	} catch (err) {
		if (isSoftNetworkError(err)) {
			warnings.push(`GET ${searchUrl} network error: ${err.message}`);
		} else {
			errors.push(`GET ${searchUrl} error: ${err.message}`);
		}
	}

	// 3. First cover HEAD check
	const firstItem = popJson?.items?.[0];
	const rawCover = firstItem?.mediumImage || firstItem?.image;
	if (rawCover) {
		const clean = String(rawCover).replace(/^\/?(?:static\/)?/, "");
		const coverUrl = `https://cdn.atsu.moe/static/${clean}`;
		try {
			const res = await timedFetch(coverUrl, {
				method: "HEAD",
				headers: { "User-Agent": "Aidoku" },
			});
			if (res.status >= 400 && res.status < 500) {
				errors.push(`HEAD ${coverUrl} returned HTTP ${res.status}`);
			} else if (res.status >= 500) {
				warnings.push(`HEAD ${coverUrl} returned transient HTTP ${res.status}`);
			}
		} catch (err) {
			if (isSoftNetworkError(err)) {
				warnings.push(`HEAD ${coverUrl} network error: ${err.message}`);
			} else {
				errors.push(`HEAD ${coverUrl} error: ${err.message}`);
			}
		}
	}

	return { ok: errors.length === 0, hard: errors.length > 0, errors, warnings };
}

async function smokeWeebCentral(crateDir) {
	const errors = [];
	const warnings = [];
	const libRs = readIfExists(path.join(crateDir, "src", "lib.rs"));
	const baseUrl = extractConstString(libRs, "BASE_URL") || "https://weebcentral.com";
	const referer = extractConstString(libRs, "REFERER") || `${baseUrl}/`;
	const headers = { "User-Agent": FALLBACK_UA, Referer: referer };

	const checks = [
		{ url: `${baseUrl}/`, needle: "Hot Updates" },
		{
			url: `${baseUrl}/search/data?limit=2&offset=0&display_mode=Full+Display`,
			needle: "<article",
		},
	];

	for (const { url, needle } of checks) {
		try {
			const res = await timedFetch(url, { headers });
			if (res.status >= 400 && res.status < 500) {
				errors.push(`GET ${url} returned HTTP ${res.status}`);
			} else if (res.status >= 500) {
				warnings.push(`GET ${url} returned transient HTTP ${res.status}`);
			} else {
				const html = await res.text();
				if (!html.includes(needle)) {
					errors.push(`GET ${url} missing expected marker "${needle}"`);
				}
			}
		} catch (err) {
			if (isSoftNetworkError(err)) {
				warnings.push(`GET ${url} network error: ${err.message}`);
			} else {
				errors.push(`GET ${url} error: ${err.message}`);
			}
		}
	}

	return { ok: errors.length === 0, hard: errors.length > 0, errors, warnings };
}

async function smokeMangaDex(crateDir) {
	const errors = [];
	const warnings = [];
	const libRs = readIfExists(path.join(crateDir, "src", "lib.rs"));
	const apiUrl = extractConstString(libRs, "API_URL") || "https://api.mangadex.org";
	const url = `${apiUrl}/manga?limit=1`;
	try {
		const res = await timedFetch(url, {
			headers: { "User-Agent": "Aidoku", Referer: "https://mangadex.org/" },
		});
		if (res.status >= 400 && res.status < 500) {
			errors.push(`GET ${url} returned HTTP ${res.status}`);
		} else if (res.status >= 500) {
			warnings.push(`GET ${url} returned transient HTTP ${res.status}`);
		} else {
			const json = await res.json().catch(() => null);
			if (!json || !Array.isArray(json.data)) {
				errors.push(`GET ${url} returned invalid JSON payload`);
			}
		}
	} catch (err) {
		if (isSoftNetworkError(err)) {
			warnings.push(`GET ${url} network error: ${err.message}`);
		} else {
			errors.push(`GET ${url} error: ${err.message}`);
		}
	}
	return { ok: errors.length === 0, hard: errors.length > 0, errors, warnings };
}

const SMOKE_RUNNERS = {
	"en.atsumaru": smokeAtsumaru,
	"en.weebcentral": smokeWeebCentral,
	"multi.mangadex": smokeMangaDex,
};

export async function runSmokeTest(sourceId, crateDir) {
	const runner = SMOKE_RUNNERS[sourceId];
	if (!runner) {
		return { ok: true, skipped: true, errors: [], warnings: [] };
	}
	return runner(crateDir);
}

async function main() {
	const args = process.argv.slice(2);
	const strict = args.includes("--strict");
	const requested = args.filter((a) => !a.startsWith("-"));
	const ids = requested.length > 0 ? requested : Object.keys(SMOKE_RUNNERS);

	let failed = false;
	for (const id of ids) {
		const crateDir = path.join(ROOT_DIR, "sources", id);
		if (!fs.existsSync(crateDir)) {
			console.error(`[fail] ${id}: directory not found (${crateDir})`);
			failed = true;
			continue;
		}
		const res = await runSmokeTest(id, crateDir);
		if (res.skipped) {
			console.log(`[skip] ${id}: no smoke test registered`);
			continue;
		}
		if (res.ok) {
			const note = res.warnings.length ? ` (warn: ${res.warnings.join("; ")})` : "";
			console.log(`[ok]   ${id}${note}`);
			if (strict && res.warnings.length > 0) failed = true;
		} else {
			console.error(`[fail] ${id}: ${res.errors.join(" | ")}`);
			failed = true;
		}
	}

	if (failed) process.exit(1);
}

const isDirectRun =
	process.argv[1] && path.resolve(process.argv[1]) === path.resolve(__filename);
if (isDirectRun) {
	main().catch((err) => {
		console.error(err);
		process.exit(1);
	});
}
