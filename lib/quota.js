// Pure helpers (no `vscode` dependency) so they can be unit-tested with plain Node.
const { processQuotaJson, parseWmicOutput, parseNetstatPorts } = require('./proxy-ext-fast');

// Available models for quick switching
const MODELS = [
    { label: '⚡ Flash', model: 'gemini-3-flash', description: 'Fast tasks' },
    { label: '💎 Pro', model: 'gemini-3-pro-high', description: 'Complex coding' },
    { label: '🎭 Opus', model: 'claude-opus-4-5-thinking', description: 'Deep reasoning' },
    { label: '🎵 Sonnet', model: 'claude-sonnet-4-5-thinking', description: 'Balanced' },
    { label: '🌐 Grok', model: 'pplx-grok', description: 'With web search' },
    { label: '🔍 Perplexity', model: 'sonar', description: 'Search focused' },
];

// remainingFraction (0..1, number or numeric string) -> whole percent; null when unknown or not a number
function fractionToPercent(info) {
    if (!info) return null;
    const raw = info.remainingFraction;
    if (typeof raw !== 'number' && typeof raw !== 'string') return null;
    if (typeof raw === 'string' && raw.trim() === '') return null;
    const pct = Math.round(Number(raw) * 100);
    return Number.isFinite(pct) ? pct : null;
}

// Process /account-limits response - aggregate by model family
function processQuotaData(json) {
    if (!json || !Array.isArray(json.accounts) || json.accounts.length === 0) {
        return { claudeQuota: null, geminiQuota: null, claudeModels: [], geminiModels: [], accounts: [], totalAccounts: 0 };
    }

    const accounts = json.accounts;
    const modelMins = new Map(); // modelId -> running minimum pct (avoids array alloc & spread stack overflow)
    const accountSummaries = [];

    for (const acc of accounts) {
        // Skip unhealthy accounts and malformed entries (one bad entry must not drop the whole refresh)
        if (!acc || acc.status !== 'ok' || !acc.limits || typeof acc.limits !== 'object') continue;

        for (const [modelId, info] of Object.entries(acc.limits)) {
            const pct = fractionToPercent(info);
            if (pct !== null) {
                const prev = modelMins.get(modelId);
                if (prev === undefined || pct < prev) modelMins.set(modelId, pct);
            }
        }

        accountSummaries.push({
            email: acc.email,
            limits: acc.limits
        });
    }

    // Aggregate by family - use MINIMUM across accounts (conservative)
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

    return {
        claudeQuota,
        geminiQuota,
        claudeModels: claudeModels.sort((a, b) => a.id.localeCompare(b.id)),
        geminiModels: geminiModels.sort((a, b) => a.id.localeCompare(b.id)),
        accounts: accountSummaries,
        totalAccounts: json.totalAccounts || accounts.length
    };
}

// Lowest remaining Claude/Gemini percentage for one account, each paired with the reset time of
// the model that has that lowest quota (the popup shows them side by side)
function summarizeAccountLimits(limits) {
    const claude = { pct: null, reset: null };
    const gemini = { pct: null, reset: null };

    for (const [modelId, info] of Object.entries(limits || {})) {
        const pct = fractionToPercent(info);
        if (pct === null) continue;
        const family = modelId.includes('claude') ? claude : modelId.includes('gemini') ? gemini : null;
        if (!family) continue;
        if (family.pct === null || pct < family.pct) {
            family.pct = pct;
            family.reset = info.resetTime || null;
        } else if (pct === family.pct && !family.reset && info.resetTime) {
            family.reset = info.resetTime;   // tied for lowest: keep a known reset time
        }
    }

    return { claudePct: claude.pct, geminiPct: gemini.pct, claudeReset: claude.reset, geminiReset: gemini.reset };
}

// Sort accounts by Claude quota descending (accounts with Claude available at top)
function sortAccountsByClaudeQuota(accounts) {
    return (accounts || [])
        .map(acc => ({ acc, ...summarizeAccountLimits(acc && acc.limits) }))
        .sort((a, b) => {
            const aPct = a.claudePct !== null ? a.claudePct : -1;
            const bPct = b.claudePct !== null ? b.claudePct : -1;
            return bPct - aPct;
        });
}

function shortEmail(email) {
    if (!email) return 'unknown';
    return String(email).split('@')[0];
}

function createSmallQuotaBar(percent) {
    // Clamp so out-of-range input never makes String.repeat throw
    const pct = Math.min(100, Math.max(0, Number(percent) || 0));
    const filled = Math.round(pct / 10);
    const empty = 10 - filled;
    // Use same-size block characters: ▰ for filled, ▱ for empty
    return '▰'.repeat(filled) + '▱'.repeat(empty);
}

function formatResetTime(resetDate, now = new Date()) {
    const diff = resetDate.getTime() - now.getTime();

    if (!(diff > 0)) {
        return 'soon';
    }

    const hours = Math.floor(diff / (1000 * 60 * 60));
    const minutes = Math.floor((diff % (1000 * 60 * 60)) / (1000 * 60));

    if (hours > 0) {
        return `in ${hours}h ${minutes}m`;
    } else if (minutes > 0) {
        return `in ${minutes}m`;
    } else {
        return 'soon';
    }
}

function getDisplayName(model) {
    if (typeof model !== 'string' || !model) return '❓';
    const m = model.toLowerCase();
    if (m.includes('flash')) return '⚡ Flash';
    if (m.includes('pro')) return '💎 Pro';
    if (m.includes('opus')) return '🎭 Opus';
    if (m.includes('sonnet')) return '🎵 Sonnet';
    if (m.includes('haiku')) return '📝 Haiku';
    if (m.includes('grok')) return '🌐 Grok';
    if (m.includes('pplx') || m.includes('sonar')) return '🔍 Perplexity';
    return model.length > 15 ? model.substring(0, 12) + '...' : model;
}

// `parseWmicOutput` and `parseNetstatPorts` are implemented in `lib/proxy-ext-fast.js`
// (Rust N-API v3 with 100%-parity linear-time pure-JS fallback, toggled by CLAUDE_PROXY_EXT_FORCE_JS=1).

// Parse a GetUserStatus response body. Returns { email, plan } or null; throws on invalid JSON
function parseUserStatusResponse(data) {
    const json = JSON.parse(data);
    const userStatus = json && json.userStatus;
    if (!userStatus) return null;
    const planInfo = userStatus.planStatus?.planInfo;
    return {
        email: userStatus.email,
        plan: planInfo?.planDisplayName || planInfo?.planName
    };
}

module.exports = {
    MODELS,
    processQuotaData,
    processQuotaJson,
    summarizeAccountLimits,
    sortAccountsByClaudeQuota,
    shortEmail,
    createSmallQuotaBar,
    formatResetTime,
    getDisplayName,
    parseWmicOutput,
    parseNetstatPorts,
    parseUserStatusResponse
};
