'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const { serverOptions } = require('../server.cjs');
const manifest = require('../package.json');

test('client uses stdio in trusted workspaces for both Corbo suffixes', () => {
    assert.equal(manifest.main, './extension.cjs');
    assert.equal(manifest.capabilities.untrustedWorkspaces.supported, 'limited');
    assert.deepEqual(manifest.contributes.languages[0].extensions, ['.crb', '.corbo']);
    assert.ok(manifest.dependencies['vscode-languageclient']);
    assert.deepEqual(serverOptions({ get() {} }).args, ['lsp']);
});

test('custom paths are passed as separate arguments', () => {
    const settings = { 'server.path': '/My Tools/corboc', 'server.stdlib': '/src/lib std' };
    assert.deepEqual(serverOptions({ get: key => settings[key] }), {
        command: settings['server.path'],
        args: ['lsp', '--stdlib-dir', settings['server.stdlib']]
    });
});
