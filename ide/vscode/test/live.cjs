// Run from the extension directory with node test/live.cjs /path/to/corboc.
'use strict';
const assert = require('node:assert/strict');
const { spawn } = require('node:child_process');
const os = require('node:os');
const { pathToFileURL } = require('node:url');
const path = require('node:path');
const rpc = require('vscode-jsonrpc/node');
const { serverOptions } = require('../server.cjs');

async function run() {
    const { command, args } = serverOptions({ get: key => key === 'server.path' ? process.argv[2] : undefined });
    // LanguageClient appends this option for TransportKind.stdio.
    const child = spawn(command, [...args, '--stdio'], { stdio: ['pipe', 'pipe', 'inherit'] });
    const connection = rpc.createMessageConnection(
        new rpc.StreamMessageReader(child.stdout), new rpc.StreamMessageWriter(child.stdin)
    );
    const uri = pathToFileURL(path.join(os.tmpdir(), 'corbo-check-' + process.pid + '.crb')).href;
    const timeout = setTimeout(() => child.kill(), 20000);
    const exit = new Promise((resolve, reject) => {
        child.on('error', reject);
        child.on('exit', code => code === 0 ? resolve() : reject(new Error('Server exit ' + code)));
    });
    function waitFor(test) {
        return new Promise(resolve => {
            const listener = connection.onNotification('textDocument/publishDiagnostics', event => {
                if (event.uri === uri && test(event)) {
                    listener.dispose();
                    resolve(event);
                }
            });
        });
    }
    try {
        connection.listen();
        const init = await connection.sendRequest('initialize', { processId: process.pid, rootUri: null, capabilities: {} });
        assert.equal(init.capabilities.positionEncoding, 'utf-16');
        await connection.sendNotification('initialized', {});
        const bad = waitFor(e => e.version === 1 && e.diagnostics.length > 0);
        await connection.sendNotification('textDocument/didOpen', { textDocument: {
            uri, version: 1, languageId: 'corbo', text: 'const N:i64=1/0;fn main(){}'
        } });
        const event = await Promise.race([bad, exit]);
        assert.equal(event.diagnostics[0].code, 'E0704');
        const fixed = waitFor(e => e.version === 2);
        await connection.sendNotification('textDocument/didChange', {
            textDocument: { uri, version: 2 }, contentChanges: [{ text: 'fn main() {}' }]
        });
        assert.deepEqual((await Promise.race([fixed, exit])).diagnostics, []);
        await connection.sendNotification('textDocument/didClose', { textDocument: { uri } });
        await connection.sendRequest('shutdown');
        await connection.sendNotification('exit');
        await exit;
        console.log('Live corboc diagnostics and shutdown passed');
    } finally {
        clearTimeout(timeout);
        connection.dispose();
        if (child.exitCode === null) child.kill();
    }
}

run().catch(error => { console.error(error); process.exitCode = 1; });
