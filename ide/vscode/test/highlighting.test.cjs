const { test, before } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const load = require('../grammar.cjs');

let grammar, colors;
before(async () => { ({ grammar, colors } = await load(undefined, process.env.VSCODE_CPP_EXTENSION)); });

function scan(source, file = 'snippet') {
    let state = null;
    const tokens = [];
    for (const [i, line] of source.split(/\r?\n/).entries()) {
        const result = grammar.tokenizeLine(line, state, 1000);
        assert.ok(!result.stoppedEarly, file + ':' + (i + 1));
        state = result.ruleStack;
        for (const { startIndex, endIndex, scopes } of result.tokens) {
            tokens.push({ text: line.slice(startIndex, endIndex), scopes });
        }
    }
    assert.equal(state.depth, 1, 'Unclosed grammar context in ' + file);
    return (text, scope) => assert.ok(
        tokens.some(t => t.text === text && t.scopes.includes(scope)),
        JSON.stringify({ text, scope, found: tokens.filter(t => t.text === text) })
    );
}

test('constructors, storage, fields, partial inputs and scoped returns', () => {
    const has = scan(`use std::Vector;
        #(type:T)
        pub struct Slots: storage<T>(items) {
            items: [T];
            pub new() {}
            alias push = new;
            system fn offset(self) usize { return self.items.len() * T::SIZE; }
        }
        struct Lease: scope !send {}
        fn first(batch: read Batch{values}) scope Lease
        #(return: partial batch.values in scope(i: unique)) {}`);
    has('Slots', 'entity.name.type.struct.corbo');
    has('Vector', 'entity.name.type.corbo');
    has('storage', 'storage.modifier.provider.corbo');
    has('new', 'entity.name.function.constructor.corbo');
    has('push', 'entity.name.function.corbo');
    has('system', 'storage.modifier.corbo');
    has('items', 'variable.other.property.corbo');
    has('SIZE', 'variable.other.constant.corbo');
    has('!send', 'storage.modifier.ownership.corbo');
    has('scope', 'storage.modifier.ownership.corbo');
    has('values', 'meta.partial.corbo');
    has('return', 'entity.other.attribute-name.annotation.corbo');
    has('partial', 'storage.modifier.relationship.corbo');
    has('unique', 'storage.modifier.relationship.corbo');
});

test('!auto is a single storage modifier only in a constructor alias', () => {
    const source = 'alias new = !auto new;';
    const has = scan(source);
    has('!auto', 'storage.modifier.provider.corbo');
    has('new', 'entity.name.function.constructor.corbo');
    scan('alias new =\n    !auto\n    new;')('!auto', 'storage.modifier.provider.corbo');
    const { tokens } = grammar.tokenizeLine2(source);
    const start = source.indexOf('!auto');
    const i = tokens.findIndex((offset, index) => index % 2 === 0 && offset === start);
    assert.ok(i >= 0);
    assert.equal(colors[(tokens[i + 1] >>> 15) & 511], '#80D7C6');

    const normal = scan('let manual = !auto; let s = "!auto"; // !auto');
    normal('!', 'keyword.operator.corbo');
    normal('auto', 'variable.other.readwrite.corbo');
    normal('!auto', 'string.quoted.double.corbo');
    normal('// !auto', 'comment.line.double-slash.corbo');
});

test('contracts, feature signatures and contextual names', () => {
    const has = scan(`#(type:K is i8 | i16 | isize with {
            fn eq(self: read, other: read Self) bool;
        })
        pub async fn send(value: retain read send K) {
            let item := stream.read();
            channel.send(item).await?;
        }
        extend u32 | u64 { pub fn hash(self: read) usize { return 0; } }`);
    has('is', 'keyword.operator.variant.corbo');
    has('with', 'keyword.operator.constraint.corbo');
    has('eq', 'entity.name.function.corbo');
    has('extend', 'storage.type.corbo');
    has('isize', 'support.type.primitive.corbo');
    has('other', 'variable.parameter.corbo');
    for (const name of ['read', 'send']) {
        has(name, 'storage.modifier.ownership.corbo');
        has(name, 'entity.name.function.call.corbo');
    }
    has('send', 'entity.name.function.corbo');
    has('retain', 'storage.modifier.ownership.corbo');
    has(':=', 'keyword.operator.assignment.corbo');
    has('await', 'keyword.control.corbo');
    has('?', 'keyword.operator.propagation.corbo');
});

test('literals, ranges, annotations and native boundaries', () => {
    const has = scan(String.raw`#(datastack:region_size=64K)
        #(if:target.os == "linux")
        enum Result { Ok(T), #(?) Err(E) }
        guarantee(i != j);
        let piece = narrow(text, text.bytes[1..3]);
        let n = 2.5;
        let c = '\n';
        let s = "return //";
        // addrof
        unchecked { const p = addrof(n); let x = valueof<f64>(p); }
        #(endif)
        match r { Result::Ok(v) => { return v; }, _ => {} }`);
    has('guarantee', 'keyword.control.guarantee.corbo');
    has('64K', 'constant.numeric.size.corbo');
    has('os', 'variable.other.property.corbo');
    has('Err', 'constant.other.enum.corbo');
    has('Ok', 'constant.other.enum.corbo');
    has('1', 'constant.numeric.integer.corbo');
    has('..', 'keyword.operator.range.corbo');
    has('3', 'constant.numeric.integer.corbo');
    has('2.5', 'constant.numeric.float.corbo');
    has('\\n', 'constant.character.escape.corbo');
    has('return //', 'string.quoted.double.corbo');
    has('// addrof', 'comment.line.double-slash.corbo');
    for (const builtin of ['narrow', 'addrof', 'valueof']) has(builtin, 'support.function.builtin.corbo');
});

test('native headers, nested braces, interpolations and assembly', () => {
    const has = scan([
        'unchecked {',
        '    @c++(includes={"stdint.h"}) { if (x) { f(${value}); } }',
        '    @c { ${result} = 4; }',
        '    @asm { mov x0, ${word} }',
        '} return true;'
    ].join('\n'));
    has('stdint.h', 'string.quoted.double.corbo');
    has('${value}', 'meta.embedded.block.cpp.corbo');
    has('${result}', 'meta.embedded.block.c.corbo');
    for (const operand of ['${word}', '${value}', '${result}']) has(operand, 'variable.other.interpolation.corbo');
    has('x0', 'variable.language.register.assembly');
    has('return', 'keyword.control.corbo');
    has('true', 'constant.language.boolean.corbo');
});

test('Corbo Night uses italic coral only for contract keywords in signatures', () => {
    const lines = [
        'fn index(self, i: read usize) T',
        '    leaves self - .data[i] { return self.data[i]; }',
        'fn get(self) T from self.value { return self.value; }',
        'new(source: Input) inherits source {}',
        'fn join(self) T: drops required {}',
        'fn finish(self):required drops {}',
        'fn from(required: T) { let drops = Parser::from(required); }',
        'let s = "from"; // leaves',
        'fn count(self) i64: self.required;',
        'x.inherits();'
    ];
    const coral = [];
    let state = null;
    for (const line of lines) {
        const { tokens, ruleStack } = grammar.tokenizeLine2(line, state);
        state = ruleStack;
        for (let i = 0; i < tokens.length; i += 2) {
            const metadata = tokens[i + 1];
            if (colors[(metadata >>> 15) & 511] !== '#F07178') continue;
            assert.ok(metadata & (1 << 11), 'expected italic in ' + line);
            coral.push(line.slice(tokens[i], tokens[i + 2] ?? line.length));
        }
    }
    assert.deepEqual(coral, ['leaves', 'from', 'inherits', 'drops', 'required', 'required', 'drops']);
});

test('struct names retain the Corbo Night color with or without semantic tokens', () => {
    const theme = require('../themes/corbo-night.json');
    assert.equal(theme.semanticTokenColors.struct, '#A7C9FA');
    for (const line of ['struct Item {}', 'let value: Item;', 'Item::new()', 'Vector<Item>']) {
        const { tokens } = grammar.tokenizeLine2(line, null);
        const at = line.indexOf('Item');
        let i = 0;
        while (i + 2 < tokens.length && tokens[i + 2] <= at) i += 2;
        assert.equal(colors[(tokens[i + 1] >>> 15) & 511], theme.semanticTokenColors.struct, line);
    }
});

test('Corbo Night distinguishes keywords, names, types, fields, numbers and strings', () => {
    const line = 'fn draw(item: Item) { item.value = 42; log("ok"); }';
    const { tokens } = grammar.tokenizeLine2(line, null);
    function color(text) {
        const at = line.indexOf(text);
        let i = 0;
        while (i + 2 < tokens.length && tokens[i + 2] <= at) i += 2;
        return colors[(tokens[i + 1] >>> 15) & 511];
    }
    assert.equal(new Set(['fn', 'draw', 'Item', 'value', '42', 'ok'].map(color)).size, 6);
});

test('every installed std source and client finishes in the root scope', () => {
    const std = path.join(__dirname, '../../../stdlib');
    const files = fs.readdirSync(std, { recursive: true }).filter(f => f.endsWith('.crb'));
    assert.ok(files.length > 0);
    for (const file of files) scan(fs.readFileSync(path.join(std, file), 'utf8'), file);
});

test('discriminant tests in guarded and postfix conditions', () => {
    const has = scan('if event is Event::Ready(n); n > 10 { return if event is not Event::Ready; }');
    has('is', 'keyword.operator.variant.corbo');
    has('is not', 'keyword.operator.variant.corbo');
});

test('gold tests and mint guarantee use exact token ranges and survive edits', () => {
    const { decorate } = require('../decorations.cjs');
    const lines = [
        '#(type:T is i64 with {})',
        'if event is not Event::Ready { guarantee(ok); }',
        'if e is Some(x) { guarantee (x > 0); }',
        'let s = "guarantee is not Some"; // guarantee(true)',
        'unchecked { @c++ { guarantee(false); } }',
        'let guarantee_count = 1;'
    ];
    const document = { languageId: 'corbo', lineCount: lines.length, lineAt: i => ({ text: lines[i] }) };
    const seen = new Map();
    const editor = { document, setDecorations(style, ranges) {
        seen.set(style.color, ranges.map(r => lines[r.line].slice(r.start, r.end)));
    }};
    let change;
    const context = { subscriptions: [] };
    decorate({
        Range: class { constructor(line, start, _, end) { Object.assign(this, { line, start, end }); } },
        DecorationRangeBehavior: { ClosedClosed: 1 },
        window: { visibleTextEditors: [editor], createTextEditorDecorationType: x => x,
            onDidChangeVisibleTextEditors() {} },
        workspace: { onDidChangeTextDocument(cb) { change = cb; } }
    }, context, grammar);
    assert.deepEqual(seen.get('#F5CE78'), ['is', 'is not', 'is']);
    assert.deepEqual(seen.get('#80D7C6'), ['guarantee', 'guarantee']);
    assert.equal(context.subscriptions[1].backgroundColor, '#20473E');
    assert.equal(context.subscriptions[1].borderRadius, '4px');
    const { tokens } = grammar.tokenizeLine2(lines[1], null);
    for (const [word, color] of [['is not', '#F5CE78'], ['guarantee', '#80D7C6']]) {
        const at = lines[1].indexOf(word);
        const index = tokens.findIndex((value, i) => i % 2 === 0 && value === at);
        assert.equal(colors[(tokens[index + 1] >>> 15) & 511], color);
    }
    lines[1] = 'unchecked { @c++ {';
    lines[3] = '} }';
    change({ document });
    assert.deepEqual(seen.get('#80D7C6'), []);
    assert.deepEqual(seen.get('#F5CE78'), ['is']);
});
