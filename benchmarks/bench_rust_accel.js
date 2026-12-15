#!/usr/bin/env node
// Reproducible benchmark: Fat-LTO Rust N-API v3 (`rust/claude-proxy-ext-fast`) vs Pure-JS fallback.
//
// Usage:
//   npm run build:rust
//   npm run bench

const assert = require('node:assert/strict');
const { performance } = require('node:perf_hooks');
const fast = require('../lib/proxy-ext-fast');

if (!fast.isNativeActive()) {
    console.error('Native Rust addon not loaded. Build with `npm run build:rust` and unset CLAUDE_PROXY_EXT_FORCE_JS.');
    process.exit(1);
}

// 1. Large /account-limits JSON payload (500 accounts x 6 models)
const accounts = [];
for (let i = 0; i < 500; i++) {
    accounts.push({
        email: `account_${i}@example.com`,
        status: i % 15 === 0 ? 'error' : 'ok',
        limits: {
            'claude-opus-4-5-thinking': { remainingFraction: ((i * 7) % 100) / 100, resetTime: '2026-12-16T00:00:00Z' },
            'claude-sonnet-4-5-thinking': { remainingFraction: ((i * 11) % 100) / 100, resetTime: '2026-12-16T01:00:00Z' },
            'claude-haiku-4-5': { remainingFraction: 0.95 },
            'gemini-3-pro-high': { remainingFraction: ((i * 13) % 100) / 100, resetTime: '2026-12-16T02:00:00Z' },
            'gemini-3-flash': { remainingFraction: 0.88 },
            'gemini-2-5-pro': { remainingFraction: i % 5 === 0 ? null : 0.72 }
        }
    });
}
const quotaJson = JSON.stringify({ totalAccounts: accounts.length, accounts });

// 2. Large Windows netstat -ano table (3,000 rows)
const netstatLines = [];
for (let i = 0; i < 3000; i++) {
    const pid = i % 100 === 0 ? 4242 : 1000 + (i % 900);
    const state = i % 3 === 0 ? 'LISTENING' : 'ESTABLISHED';
    const addr = i % 2 === 0 ? `127.0.0.1:${20000 + (i % 40000)}` : `[::1]:${20000 + (i % 40000)}`;
    netstatLines.push(`  TCP    ${addr.padEnd(22)} 0.0.0.0:0              ${state.padEnd(15)} ${pid}`);
}
const netstatOutput = netstatLines.join('\r\n');

// 3. Large wmic /format:list output (1,000 processes, matching server near end)
const wmicRecords = [];
for (let i = 0; i < 999; i++) {
    wmicRecords.push(`CommandLine=C:\\Program Files\\Tools\\worker_${i}.exe --port ${10000 + i}\r\r\nProcessId=${2000 + i}`);
}
wmicRecords.push('CommandLine=C:\\Antigravity\\language_server_windows_x64.exe --csrf_token tok-bench-4242 --port 0\r\r\nProcessId=4242');
const wmicOutput = '\r\r\n' + wmicRecords.join('\r\r\n\r\r\n') + '\r\r\n';

// 4. Secret & log redaction corpus (2,000 error/log lines)
const synthKey = 'AIza' + 'Sy' + 'b'.repeat(33);
const synthSk = ['s' + 'k', 'ant', 'api03', 'bench00000000001'].join('-');
const logLines = Array.from(
    { length: 2000 },
    (_, i) =>
        `[Claude Proxy] POST http://user:pass${i}@localhost:8080/session-model ` +
        `Authorization: Bearer tok_${i}_abcdef123456 --csrf_token=csrf_${i} ` +
        `{"access_token":"at_${i}","api_key":"${synthKey}","client":"${synthSk}"}`
);
const bigLog = logLines.join('\n');

// Verify 100% parity before timing
assert.deepEqual(fast.processQuotaJson(quotaJson), fast.processQuotaJsonJs(quotaJson));
assert.deepEqual(fast.parseNetstatPorts(netstatOutput, 4242), fast.parseNetstatPortsJs(netstatOutput, 4242));
assert.deepEqual(fast.parseWmicOutput(wmicOutput), fast.parseWmicOutputJs(wmicOutput));
assert.equal(fast.redactSecrets(bigLog), fast.redactSecretsJs(bigLog));
assert.deepEqual(fast.redactSecretsBatch(logLines), logLines.map(fast.redactSecretsJs));

function bench(fn, iters = 25, warmup = 5) {
    for (let i = 0; i < warmup; i++) fn();
    const times = [];
    for (let i = 0; i < iters; i++) {
        const t0 = performance.now();
        fn();
        times.push(performance.now() - t0);
    }
    times.sort((a, b) => a - b);
    return times[Math.floor(times.length / 2)];
}

const rows = [];
function compare(label, jsFn, rustFn) {
    const jsMs = bench(jsFn);
    const rustMs = bench(rustFn);
    rows.push({ label, jsMs, rustMs, speedup: jsMs / rustMs });
}

compare(
    `Quota JSON parse + aggregation + sort (${Math.round(quotaJson.length / 1024)} KB / 500 accounts)`,
    () => fast.processQuotaJsonJs(quotaJson),
    () => fast.processQuotaJson(quotaJson)
);
compare(
    'Windows netstat -ano PID port scan (3,000 rows)',
    () => fast.parseNetstatPortsJs(netstatOutput, 4242),
    () => fast.parseNetstatPorts(netstatOutput, 4242)
);
compare(
    'Windows wmic /format:list scan (1,000 processes)',
    () => fast.parseWmicOutputJs(wmicOutput),
    () => fast.parseWmicOutput(wmicOutput)
);
compare(
    `Secret & credential redaction (${Math.round(bigLog.length / 1024)} KB / 2,000 lines)`,
    () => fast.redactSecretsJs(bigLog),
    () => fast.redactSecrets(bigLog)
);

console.log(`Claude-Proxy-Extension Rust N-API v3 Benchmark (Node ${process.version}, native=${fast.isNativeActive()})\n`);
console.log('| Workload | Pure JS (median ms) | Rust N-API v3 (median ms) | Speedup |');
console.log('| --- | ---: | ---: | ---: |');
for (const r of rows) {
    console.log(`| ${r.label} | ${r.jsMs.toFixed(2)} | ${r.rustMs.toFixed(2)} | **${r.speedup.toFixed(2)}x** |`);
}
