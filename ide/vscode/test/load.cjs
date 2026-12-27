const fs = require('node:fs');
const path = require('node:path');
const onig = require('vscode-oniguruma');
const tm = require('vscode-textmate');
const manifest = require('../package.json');

async function load(themeFile) {
    await onig.loadWASM(fs.readFileSync(require.resolve('vscode-oniguruma/release/onig.wasm')));
    const grammars = new Map();
    function add(dir, pkg) {
        for (const entry of pkg.contributes.grammars) {
            grammars.set(entry.scopeName, path.resolve(dir, entry.path));
        }
    }
    add(path.resolve(__dirname, '..'), manifest);
    const cpp = process.env.VSCODE_CPP_EXTENSION;
    if (cpp) add(cpp, require(path.resolve(cpp, 'package.json')));
    const theme = JSON.parse(fs.readFileSync(themeFile || path.resolve(__dirname, '..', manifest.contributes.themes[0].path)));
    const registry = new tm.Registry({
        theme: { settings: theme.tokenColors },
        onigLib: Promise.resolve({
            createOnigScanner: patterns => new onig.OnigScanner(patterns),
            createOnigString: source => new onig.OnigString(source),
        }),
        loadGrammar: async scope => {
            const file = grammars.get(scope);
            return file ? tm.parseRawGrammar(fs.readFileSync(file, 'utf8'), file) : null;
        },
    });
    const grammar = await registry.loadGrammar('source.corbo');
    return { grammar, colors: registry.getColorMap() };
}
module.exports = load;
