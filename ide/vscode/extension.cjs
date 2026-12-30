'use strict';

const vscode = require('vscode');
const { LanguageClient, TransportKind } = require('vscode-languageclient/node');
const { serverOptions } = require('./server.cjs');
let client;

async function activate(context) {
    try {
        await require('./decorations.cjs').install(vscode, context);
    } catch (error) {
        console.warn('Corbo keyword decorations unavailable', error);
    }
    if (!vscode.workspace.isTrusted) return;
    const config = vscode.workspace.getConfiguration('corbo');
    if (!config.get('server.enabled', true)) return;

    const options = serverOptions(config);
    const files = vscode.workspace.createFileSystemWatcher('**/*.{crb,corbo}');
    const manifests = vscode.workspace.createFileSystemWatcher('**/package.toml');
    context.subscriptions.push(files, manifests);
    client = new LanguageClient('corbo', 'Corbo', {
        ...options,
        transport: TransportKind.stdio
    }, {
        documentSelector: [{ language: 'corbo', scheme: 'file' }],
        synchronize: { fileEvents: [files, manifests] }
    });
    try {
        await client.start();
    } catch (error) {
        client = undefined;
        vscode.window.showErrorMessage(
            'Cannot start ' + options.command + ' lsp. Install corboc or set corbo.server.path and reload the window. ' + error.message
        );
    }
}

async function deactivate() {
    if (client) await client.stop();
}
module.exports = { activate, deactivate };
