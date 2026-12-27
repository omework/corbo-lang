'use strict';

const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

// VS Code launched from a desktop icon may not inherit the login shell PATH.
function serverOptions(config) {
    const cargo = process.env.CARGO_HOME || path.join(os.homedir(), '.cargo');
    const binary = path.join(cargo, 'bin', process.platform === 'win32' ? 'corboc.exe' : 'corboc');
    const command = config.get('server.path') || (fs.existsSync(binary) ? binary : 'corboc');
    const args = ['lsp'];
    const std = config.get('server.stdlib');
    if (std) args.push('--stdlib-dir', std);
    return { command, args };
}

module.exports = { serverOptions };
