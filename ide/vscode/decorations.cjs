'use strict';

const load = require('./grammar.cjs');

// TextMate themes can set foreground colors but cannot round the background.
// Reuse the bundled grammar so strings, comments and embedded code stay untouched.
function decorate(vscode, context, grammar) {
    const { window, workspace, Range, DecorationRangeBehavior } = vscode;
    const rangeBehavior = DecorationRangeBehavior.ClosedClosed;
    const gold = window.createTextEditorDecorationType({
        color: '#F5CE78', light: { color: '#895C00' }, rangeBehavior
    });
    const badge = window.createTextEditorDecorationType({
        color: '#80D7C6', backgroundColor: '#20473E', borderRadius: '4px', rangeBehavior
    });
    const cache = new WeakMap();

    function update(editor) {
        const doc = editor.document;
        if (doc.languageId !== 'corbo') return;
        // Reuse unchanged lines only when their incoming grammar state also matches.
        const lines = cache.get(doc) || [];
        cache.set(doc, lines);
        lines.length = doc.lineCount;
        const tests = [], guarantees = [];
        let state = null;
        for (let i = 0; i < doc.lineCount; ++i) {
            const text = doc.lineAt(i).text;
            let line = lines[i];
            if (!line || line.text !== text || line.input !== state) {
                const { tokens, ruleStack } = grammar.tokenizeLine(text, state);
                line = lines[i] = { text, input: state, output: ruleStack, tests: [], guarantees: [] };
                for (const { startIndex, endIndex, scopes } of tokens) {
                    const scope = scopes[scopes.length - 1];
                    if (scope === 'keyword.operator.variant.corbo') {
                        line.tests.push(new Range(i, startIndex, i, endIndex));
                    } else if (scope === 'keyword.control.guarantee.corbo') {
                        line.guarantees.push(new Range(i, startIndex, i, endIndex));
                    }
                }
            }
            state = line.output;
            tests.push(...line.tests);
            guarantees.push(...line.guarantees);
        }
        editor.setDecorations(gold, tests);
        editor.setDecorations(badge, guarantees);
    }

    context.subscriptions.push(gold, badge,
        window.onDidChangeVisibleTextEditors(editors => editors.forEach(update)),
        workspace.onDidChangeTextDocument(({ document }) => {
            for (const editor of window.visibleTextEditors) {
                if (editor.document === document) update(editor);
            }
        }));
    window.visibleTextEditors.forEach(update);
}

async function install(vscode, context) {
    const cpp = vscode.extensions.getExtension('vscode.cpp');
    const registry = await load(undefined, cpp?.extensionPath);
    context.subscriptions.push(registry);
    decorate(vscode, context, registry.grammar);
}

module.exports = { install, decorate };
