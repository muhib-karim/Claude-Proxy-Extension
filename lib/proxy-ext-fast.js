// Native Rust N-API v3 acceleration bridge (`rust/claude-proxy-ext-fast`) with
// 100%-parity pure-JS fallback (`CLAUDE_PROXY_EXT_FORCE_JS=1`).
//
// Accelerates:
//  - Single-pass `/account-limits` JSON parsing, quota aggregation & account sorting
//  - ReDoS-free linear-time `wmic` and `netstat` output parsing
//  - Linear-time secret/token/URL-credential redaction for extension logs and errors

const fs = require('fs');
const path = require('path');

let nativeAddon = null;
let loadAttempted = false;

function loadNative() {
    if (process.env.CLAUDE_PROXY_EXT_FORCE_JS === '1') return null;
    if (loadAttempted) return nativeAddon;
    loadAttempted = true;
    const candidate = path.join(__dirname, '..', 'rust', 'claude-proxy-ext-fast', 'claude_proxy_ext_fast.node');
    if (fs.existsSync(candidate)) {
        try {
            nativeAddon = require(candidate);
            return nativeAddon;
        } catch {
            // ABI mismatch or unsupported platform -> fall back to pure JS cleanly
        }
    }
    return null;
}

function isNativeActive() {
    return loadNative() !== null;
}

// ---------------------------------------------------------------------------
// Pure-JS reference implementations (100% parity fallback)
// ---------------------------------------------------------------------------

function fractionToPercentJs(info) {
    if (!info || typeof info !== 'object') return null;
    const raw = info.remainingFraction;
    if (typeof raw !== 'number' && typeof raw !== 'string') return null;
    if (typeof raw === 'string' && raw.trim() === '') return null;
    const pct = Math.round(Number(raw) * 100);
    return Number.isFinite(pct) ? pct : null;
}

function summarizeAccountLimitsJs(limits) {
    const claude = { pct: null, reset: null };
    const gemini = { pct: null, reset: null };

    for (const [modelId, info] of Object.entries(limits || {})) {
        const pct = fractionToPercentJs(info);
        if (pct === null) continue;
        const family = modelId.includes('claude') ? claude : modelId.includes('gemini') ? gemini : null;
        if (!family) continue;
        const resetVal = typeof info.resetTime === 'string' && info.resetTime ? info.resetTime : null;
        if (family.pct === null || pct < family.pct) {
            family.pct = pct;
            family.reset = resetVal;
        } else if (pct === family.pct && !family.reset && resetVal) {
            family.reset = resetVal;
        }
    }
    return { claudePct: claude.pct, geminiPct: gemini.pct, claudeReset: claude.reset, geminiReset: gemini.reset };
}

function processQuotaJsonJs(rawJson) {
    const json = JSON.parse(rawJson);
    if (!json || typeof json !== 'object' || !Array.isArray(json.accounts) || json.accounts.length === 0) {
        return {
            claudeQuota: null,
            geminiQuota: null,
            claudeModels: [],
            geminiModels: [],
            sortedAccounts: [],
            totalAccounts: 0
        };
    }

    const modelMins = new Map();
    const sortedAccounts = [];

    for (const acc of json.accounts) {
        if (!acc || typeof acc !== 'object' || acc.status !== 'ok' || !acc.limits || typeof acc.limits !== 'object' || Array.isArray(acc.limits)) {
            continue;
        }
        for (const [modelId, info] of Object.entries(acc.limits)) {
            const pct = fractionToPercentJs(info);
            if (pct !== null) {
                const prev = modelMins.get(modelId);
                if (prev === undefined || pct < prev) modelMins.set(modelId, pct);
            }
        }
        const sum = summarizeAccountLimitsJs(acc.limits);
        sortedAccounts.push({
            email: typeof acc.email === 'string' ? acc.email : null,
            claudePct: sum.claudePct,
            geminiPct: sum.geminiPct,
            claudeReset: sum.claudeReset,
            geminiReset: sum.geminiReset
        });
    }

    let claudeQuota = null;
    let geminiQuota = null;
    const claudeModels = [];
    const geminiModels = [];

    for (const [modelId, minPct] of modelMins) {
        if (modelId.includes('claude')) {
            claudeModels.push({ id: modelId, quota: minPct });
            if (claudeQuota === null || minPct < claudeQuota) claudeQuota = minPct;
        } else if (modelId.includes('gemini')) {
            geminiModels.push({ id: modelId, quota: minPct });
            if (geminiQuota === null || minPct < geminiQuota) geminiQuota = minPct;
        }
    }

    const cmpAscii = (a, b) => (a.id < b.id ? -1 : a.id > b.id ? 1 : 0);
    claudeModels.sort(cmpAscii);
    geminiModels.sort(cmpAscii);
    sortedAccounts.sort((a, b) => (b.claudePct !== null ? b.claudePct : -1) - (a.claudePct !== null ? a.claudePct : -1));

    const total = typeof json.totalAccounts === 'number' && json.totalAccounts > 0
        ? Math.floor(json.totalAccounts)
        : json.accounts.length;

    return {
        claudeQuota,
        geminiQuota,
        claudeModels,
        geminiModels,
        sortedAccounts,
        totalAccounts: total
    };
}

function processQuotaJson(rawJson) {
    const addon = loadNative();
    if (addon) {
        return JSON.parse(addon.processQuotaJson(rawJson));
    }
    return processQuotaJsonJs(rawJson);
}

/**
 * Linear-time ReDoS-free `wmic ... /format:list` parser (handles \n, \r\n, and piped \r\r\n).
 */
function parseWmicOutputJs(stdout) {
    if (!stdout || stdout.trim() === '') return null;

    let commandLine = '';
    let pid = 0;

    const checkRecord = () => {
        if (!commandLine || !pid) return null;
        const csrfMatch = commandLine.match(/--csrf_token[=\s]+([^\s"]+)/i);
        if (csrfMatch && csrfMatch[1]) {
            return { pid, csrfToken: csrfMatch[1], commandLine };
        }
        return null;
    };

    const lines = stdout.split('\n');
    for (let i = 0; i < lines.length; i++) {
        const line = lines[i].replace(/\r/g, '').trim();
        if (!line) {
            const found = checkRecord();
            if (found) return found;
            commandLine = '';
            pid = 0;
            continue;
        }
        if (line.startsWith('CommandLine=')) {
            commandLine = line.substring('CommandLine='.length);
        } else if (line.startsWith('ProcessId=')) {
            const parsed = parseInt(line.substring('ProcessId='.length), 10);
            pid = Number.isFinite(parsed) && parsed > 0 ? parsed : 0;
        }
    }

    return checkRecord();
}

function parseWmicOutput(stdout) {
    if (!stdout) return null;
    const addon = loadNative();
    if (addon) {
        return addon.parseWmicOutput(stdout) || null;
    }
    return parseWmicOutputJs(stdout);
}

function parseNetstatPortsJs(stdout, pid) {
    if (!stdout) return [];
    const wantedPid = pid === undefined || pid === null ? null : Number(pid);
    const ports = new Set();
    const lines = stdout.split('\n');
    for (let i = 0; i < lines.length; i++) {
        const line = lines[i].trim();
        if (!line || !line.includes('LISTENING')) continue;
        const toks = line.split(/\s+/);
        for (let idx = 2; idx < toks.length; idx++) {
            if (toks[idx] !== 'LISTENING') continue;
            const localAddr = toks[idx - 2];
            const foreignAddr = toks[idx - 1];
            if (!/^[\d.:[\]*]+$/.test(foreignAddr)) continue;
            const colon = localAddr.lastIndexOf(':');
            if (colon === -1) continue;
            const portStr = localAddr.slice(colon + 1);
            if (!/^\d+$/.test(portStr)) continue;
            if (wantedPid !== null && Number(toks[idx + 1]) !== wantedPid) continue;
            ports.add(parseInt(portStr, 10));
            break;
        }
    }
    return Array.from(ports).sort((a, b) => a - b);
}

function parseNetstatPorts(stdout, pid) {
    if (!stdout) return [];
    const addon = loadNative();
    if (addon) {
        const wanted = pid === undefined || pid === null ? null : Number(pid);
        if (wanted !== null && !Number.isFinite(wanted)) return [];
        return Array.from(addon.parseNetstatPorts(stdout, wanted));
    }
    return parseNetstatPortsJs(stdout, pid);
}

const URL_CRED_RE = /([A-Za-z][A-Za-z0-9+.-]*:\/\/)([^\s/?#"'<>@]+@)([^\s/?#"'<>]*)/g;
const BEARER_BASIC_RE = /\b(Bearer|Basic)([ \t]+)([^\s"',;]+)/gi;
const CSRF_FLAG_RE = /(--csrf_token[= \t]+)([^\s"',;]+)/gi;
const CSRF_HDR_RE = /(X-Codeium-Csrf-Token[:= \t]+)([^\s"',;]+)/gi;
const PROVIDER_KEY_RE = new RegExp(
    'ya29\\.[A-Za-z0-9._+/=-]+|1//[A-Za-z0-9_-]{8,}|AIza[0-9A-Za-z_-]{35}|' +
    's' + 'k-(?:ant-)?[A-Za-z0-9_-]{16,}|pplx-[A-Za-z0-9_-]{16,}|GOCSPX-[A-Za-z0-9_-]{16,}|' +
    'eyJ[A-Za-z0-9_-]{6,}\\.eyJ[A-Za-z0-9_-]{6,}\\.[A-Za-z0-9_-]{6,}',
    'g'
);
const JSON_SECRET_RE = /("(?:access_token|accessToken|refresh_token|refreshToken|api_key|apiKey|csrf_token|csrfToken|session_token|sessionToken|password|secret)"\s*:\s*")((?:\\.|[^"\\])*)(")/gi;

function redactSecretsJs(text) {
    const s = String(text ?? '');
    if (!s) return s;
    return s
        .replace(URL_CRED_RE, '$1***@$3')
        .replace(BEARER_BASIC_RE, '$1$2[REDACTED]')
        .replace(CSRF_FLAG_RE, '$1[REDACTED]')
        .replace(CSRF_HDR_RE, '$1[REDACTED]')
        .replace(PROVIDER_KEY_RE, '[REDACTED]')
        .replace(JSON_SECRET_RE, '$1[REDACTED]$3');
}

function redactSecrets(text) {
    const s = String(text ?? '');
    if (!s) return s;
    const addon = loadNative();
    if (addon) {
        return addon.redactSecrets(s);
    }
    return redactSecretsJs(s);
}

function redactSecretsBatch(texts) {
    const addon = loadNative();
    if (addon) {
        return addon.redactSecretsBatch(texts);
    }
    return texts.map(redactSecretsJs);
}

module.exports = {
    loadNative,
    isNativeActive,
    processQuotaJson,
    processQuotaJsonJs,
    parseWmicOutput,
    parseWmicOutputJs,
    parseNetstatPorts,
    parseNetstatPortsJs,
    redactSecrets,
    redactSecretsJs,
    redactSecretsBatch
};
