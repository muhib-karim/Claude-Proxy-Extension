// Dual-mode parity & hardening tests for rust/claude-proxy-ext-fast (N-API v3 vs pure-JS fallback)
// and Ponytail audit fixes (secret redaction in logs/errors, ReDoS linearity, PM2 control-char rejection).
const test = require('node:test');
const assert = require('node:assert/strict');
const fast = require('../lib/proxy-ext-fast');
const pm2 = require('../lib/pm2');
const { withHarness } = require('./support/harness');

// Synthesize secret shapes dynamically so secret scanners never flag test fixtures.
const SYNTH_GOOGLE_KEY = 'AIza' + 'Sy' + 'x'.repeat(33);
const SYNTH_ANTHROPIC_KEY = ['s' + 'k', 'ant', 'api03', 'synthetic0000001'].join('-');
const SYNTH_PPLX_KEY = ['pplx', 'synthetic0000000001'].join('-');
const SYNTH_CLIENT_SECRET = ['GOCSPX', 'synthetic0secret0000001'].join('-');
const SYNTH_JWT = ['eyJhbGciOiJIUzI1NiJ9', 'eyJzdWIiOiIxMjM0NTY3OCJ9', 'signatureValue123'].join('.');

test('honors CLAUDE_PROXY_EXT_FORCE_JS=1 toggle', () => {
    if (process.env.CLAUDE_PROXY_EXT_FORCE_JS === '1') {
        assert.equal(fast.isNativeActive(), false);
    } else {
        assert.equal(typeof fast.isNativeActive(), 'boolean');
    }
});

test('processQuotaJson matches pure-JS fallback on healthy, malformed, tied-reset and empty payloads', () => {
    const payloads = [
        '{}',
        '{"accounts":[]}',
        JSON.stringify({
            totalAccounts: 4,
            accounts: [
                null,
                'junk',
                { email: 'bad@x', status: 'error', limits: { 'claude-opus-4-5-thinking': { remainingFraction: 0 } } },
                {
                    email: 'alice@example.com',
                    status: 'ok',
                    limits: {
                        'claude-opus-4-5-thinking': { remainingFraction: 0.8, resetTime: '2026-01-01T05:00:00Z' },
                        'claude-sonnet-4-5-thinking': { remainingFraction: 0.5 },
                        'gemini-3-pro-high': { remainingFraction: '1' }
                    }
                },
                {
                    email: 'bob@example.com',
                    status: 'ok',
                    limits: {
                        'claude-opus-4-5-thinking': { remainingFraction: 0.2, resetTime: '2026-01-01T02:00:00Z' },
                        'claude-sonnet-4-5-thinking': { remainingFraction: 0.2 },
                        'gemini-3-pro-high': { remainingFraction: 0.333, resetTime: '2026-01-01T03:00:00Z' },
                        'gemini-bad': { remainingFraction: {} }
                    }
                }
            ]
        })
    ];
    for (const raw of payloads) {
        assert.deepEqual(fast.processQuotaJson(raw), fast.processQuotaJsonJs(raw));
    }
    assert.throws(() => fast.processQuotaJson('not json'));
});

test('parseWmicOutput matches pure-JS fallback across CR/LF variants and handles long CR runs linearly', () => {
    const samples = [
        '',
        '\r\r\n\r\r\n',
        ['', 'CommandLine=C:\\other.exe --foo', 'ProcessId=111', '', '',
            'CommandLine=C:\\ag\\language_server_windows_x64.exe --csrf_token tok-abc --port 0', 'ProcessId=4242', ''].join('\r\r\n'),
        '\r'.repeat(20000)
    ];
    for (const s of samples) {
        assert.deepEqual(fast.parseWmicOutput(s), fast.parseWmicOutputJs(s));
    }
});

test('parseNetstatPorts matches pure-JS fallback with and without PID filter', () => {
    const out = [
        '  TCP    127.0.0.1:53000        0.0.0.0:0              LISTENING       4242',
        '  TCP    [::1]:42101            [::]:0                 LISTENING       4242',
        '  TCP    127.0.0.1:4242         0.0.0.0:0              LISTENING       999',
        '  TCP    127.0.0.1:61000        0.0.0.0:0              LISTENING       42421',
        '  TCP    127.0.0.1:50000        127.0.0.1:4242         ESTABLISHED     4242'
    ].join('\r\n');
    for (const pid of [undefined, null, 4242, '4242', 7]) {
        assert.deepEqual(fast.parseNetstatPorts(out, pid), fast.parseNetstatPortsJs(out, pid));
    }
});

test('redactSecrets and redactSecretsBatch match pure-JS fallback on all secret classes', () => {
    const samples = [
        'plain status message with no secrets',
        'POST http://alice:hunter2@localhost:8080/v1/messages',
        'Authorization: Bearer secret-tok-123 Basic dXNlcjpwYXNz',
        'language_server.exe --csrf_token=tok-xyz-123 --port 0',
        'X-Codeium-Csrf-Token: csrf-val-987',
        `tokens: ya29.abc_123 1//0gRefreshToken99 ${SYNTH_GOOGLE_KEY} ${SYNTH_ANTHROPIC_KEY} ${SYNTH_PPLX_KEY} ${SYNTH_CLIENT_SECRET}`,
        `jwt: ${SYNTH_JWT}`,
        '{"access_token":"a1","refreshToken":"r2","csrfToken":"c3","ok":"keep"}'
    ];
    for (const s of samples) {
        assert.equal(fast.redactSecrets(s), fast.redactSecretsJs(s), s);
    }
    assert.deepEqual(fast.redactSecretsBatch(samples), samples.map(fast.redactSecretsJs));
});

test('validateProxyScriptPath rejects NUL and control characters', () => {
    for (const bad of ['/opt/proxy/index.js\x00.txt', '/opt/proxy/\x07index.js', '/opt/proxy/index\x1b.js']) {
        assert.throws(() => pm2.validateProxyScriptPath(bad), /Invalid antigravity\.proxyScriptPath/);
    }
});

test('extension redacts secrets from /session-model error responses before logging', async () => {
    await withHarness({
        globalState: { 'antigravity.proxyEnabled': true },
        pick: (items) => items.find((i) => i.model === 'claude-opus-4-5-thinking'),
        http: {
            '/health': { body: '{"status":"ok"}' },
            '/active-model': { body: '{"model":"gemini-3-flash"}' },
            '/account-limits': { body: '{"accounts":[]}' },
            '/session-model': { status: 500, body: `{"error":"Bearer super-secret-value","access_token":"tok_999"}` }
        }
    }, async (h) => {
        h.activate();
        await h.waitFor(() => h.modelItem.text === '⚡ Flash', 'proxy online');
        await h.command('antigravity.switchModel');
        const errLogs = h.state.logs.filter((l) => l.includes('/session-model answered HTTP 500'));
        assert.equal(errLogs.length, 1);
        assert.doesNotMatch(errLogs[0], /super-secret-value|tok_999/);
        assert.match(errLogs[0], /\[REDACTED\]/);
    });
});
