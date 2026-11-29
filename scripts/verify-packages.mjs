#!/usr/bin/env node
import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const ROOT_DIR = path.resolve(__dirname, "..");
const SOURCES_DIR = path.join(ROOT_DIR, "sources");

const FORBIDDEN_090_WASM_IMPORTS = [
	"webview_eval_async",
	"webview_get_cookies",
	"webview_delete_cookie",
];

// eslint-disable-next-line no-control-regex
const ANSI_RE = /\x1B\[[0-9;]*[A-Za-z]/g;

function stripAnsi(str) {
	return String(str || "").replace(ANSI_RE, "");
}

function readZipEntry(buffer, targetName) {
	const minOffset = Math.max(0, buffer.length - 65557);
	let eocdOffset = -1;
	for (let i = buffer.length - 22; i >= minOffset; i--) {
		if (
			buffer[i] === 0x50 &&
			buffer[i + 1] === 0x4b &&
			buffer[i + 2] === 0x05 &&
			buffer[i + 3] === 0x06
		) {
			eocdOffset = i;
			break;
		}
	}
	if (eocdOffset === -1) {
		throw new Error("Invalid .aix ZIP archive: EOCD not found");
	}

	const totalEntries = buffer.readUInt16LE(eocdOffset + 10);
	const cdOffset = buffer.readUInt32LE(eocdOffset + 16);
	let ptr = cdOffset;

	for (let idx = 0; idx < totalEntries; idx++) {
		if (buffer.readUInt32LE(ptr) !== 0x02014b50) {
			throw new Error(`Invalid Central Directory header at ${ptr}`);
		}
		const compressionMethod = buffer.readUInt16LE(ptr + 10);
		const compressedSize = buffer.readUInt32LE(ptr + 20);
		const nameLen = buffer.readUInt16LE(ptr + 28);
		const extraLen = buffer.readUInt16LE(ptr + 30);
		const commentLen = buffer.readUInt16LE(ptr + 32);
		const localHeaderOffset = buffer.readUInt32LE(ptr + 42);
		const name = buffer.subarray(ptr + 46, ptr + 46 + nameLen).toString("utf8");
		ptr += 46 + nameLen + extraLen + commentLen;

		if (name !== targetName) continue;

		if (buffer.readUInt32LE(localHeaderOffset) !== 0x04034b50) {
			throw new Error(`Invalid Local File Header for ${name}`);
		}
		const lhNameLen = buffer.readUInt16LE(localHeaderOffset + 26);
		const lhExtraLen = buffer.readUInt16LE(localHeaderOffset + 28);
		const dataStart = localHeaderOffset + 30 + lhNameLen + lhExtraLen;
		const slice = buffer.subarray(dataStart, dataStart + compressedSize);
		if (compressionMethod === 0) return Buffer.from(slice);
		if (compressionMethod === 8) return zlib.inflateRawSync(slice);
		throw new Error(`Unsupported compression method ${compressionMethod} for ${name}`);
	}

	throw new Error(`${targetName} not found inside .aix archive`);
}

function readLeb128(buf, offset) {
	let result = 0;
	let shift = 0;
	let pos = offset;
	while (pos < buf.length) {
		const byte = buf[pos++];
		result |= (byte & 0x7f) << shift;
		if ((byte & 0x80) === 0) {
			return [result >>> 0, pos];
		}
		shift += 7;
	}
	throw new Error("Truncated LEB128 integer in WASM");
}

function getWasmSections(wasmBuf) {
	if (wasmBuf.length < 8 || wasmBuf.readUInt32BE(0) !== 0x0061736d) {
		throw new Error("Invalid WASM magic header");
	}
	const sections = new Map();
	let pos = 8;
	while (pos < wasmBuf.length) {
		const sectionId = wasmBuf[pos++];
		const [size, nextPos] = readLeb128(wasmBuf, pos);
		sections.set(sectionId, wasmBuf.subarray(nextPos, nextPos + size));
		pos = nextPos + size;
	}
	return sections;
}

function isSafeProcessCoverExportOnly(pkgPath) {
	const zipBuf = fs.readFileSync(pkgPath);
	const wasmBuf = readZipEntry(zipBuf, "Payload/main.wasm");
	const sections = getWasmSections(wasmBuf);
	const imports = sections.get(2) || Buffer.alloc(0);
	const exports = sections.get(7) || Buffer.alloc(0);

	for (const sym of FORBIDDEN_090_WASM_IMPORTS) {
		if (imports.includes(Buffer.from(sym, "utf8"))) {
			return {
				ok: false,
				reason: `WASM imports 0.9.0-only JS host function "${sym}"`,
			};
		}
	}
	if (!exports.includes(Buffer.from("process_cover_image", "utf8"))) {
		return {
			ok: false,
			reason: "API version 0.9.0 flagged without optional process_cover_image export",
		};
	}
	return { ok: true };
}

function discoverDefaultPackages() {
	if (!fs.existsSync(SOURCES_DIR)) return [];
	return fs
		.readdirSync(SOURCES_DIR, { withFileTypes: true })
		.filter((d) => d.isDirectory())
		.map((d) => path.join(SOURCES_DIR, d.name, "package.aix"))
		.filter((p) => fs.existsSync(p))
		.sort();
}

function verifyPackage(pkgPath, allowMissingCli) {
	const relPkg = path.relative(ROOT_DIR, pkgPath).replace(/\\/g, "/");
	const res = spawnSync("aidoku", ["verify", pkgPath], {
		cwd: ROOT_DIR,
		encoding: "utf8",
	});

	if (res.error) {
		if (res.error.code === "ENOENT") {
			if (allowMissingCli) {
				console.log(`[skip] aidoku CLI not installed; skipping verify for ${relPkg}`);
				return true;
			}
			console.error(`Error: aidoku CLI not found while verifying ${relPkg}`);
			return false;
		}
		console.error(`Error running aidoku verify on ${relPkg}: ${res.error.message}`);
		return false;
	}

	const combined = stripAnsi(`${res.stdout || ""}\n${res.stderr || ""}`).trim();
	if (combined) {
		console.log(combined);
	}

	if (res.status === 0) {
		return true;
	}

	const failureLines = combined
		.split(/\r?\n/)
		.map((l) => l.trim())
		.filter((l) => /\.\.\.\s+no(?:\b|\s|\(|,|$)/i.test(l));

	if (failureLines.length === 0) {
		console.error(`[fail] ${relPkg}: aidoku verify exited with status ${res.status}`);
		return false;
	}

	let allAllowed = true;
	for (const line of failureLines) {
		if (/defined minimum version accepts api version\.\.\.\s+no\s*\(api version:\s*0\.9\.0\)/i.test(line)) {
			try {
				const check = isSafeProcessCoverExportOnly(pkgPath);
				if (check.ok) {
					console.log(
						`[ok] Allowing optional 0.9.0 export process_cover_image on ${relPkg} (0.8.4-safe)`
					);
					continue;
				}
				console.error(`[fail] ${relPkg}: ${check.reason}`);
				allAllowed = false;
			} catch (err) {
				console.error(`[fail] ${relPkg}: WASM inspection failed (${err.message})`);
				allAllowed = false;
			}
		} else {
			console.error(`[fail] ${relPkg}: ${line}`);
			allAllowed = false;
		}
	}

	return allAllowed;
}

function main() {
	const args = process.argv.slice(2);
	const allowMissingCli = args.includes("--allow-missing-cli");
	const explicitPkgs = args
		.filter((a) => !a.startsWith("-"))
		.map((a) => path.resolve(ROOT_DIR, a));

	const packages = explicitPkgs.length > 0 ? explicitPkgs : discoverDefaultPackages();
	if (packages.length === 0) {
		console.error("No package.aix files found to verify.");
		process.exit(1);
	}

	let failed = 0;
	for (const pkgPath of packages) {
		if (!fs.existsSync(pkgPath)) {
			console.error(`Package not found: ${pkgPath}`);
			failed++;
			continue;
		}
		if (!verifyPackage(pkgPath, allowMissingCli)) {
			failed++;
		}
	}

	if (failed > 0) {
		console.error(`Package verification failed for ${failed} package(s).`);
		process.exit(1);
	}
	console.log(`Package verification passed for ${packages.length} package(s).`);
}

main();
