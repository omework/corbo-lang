package org.omework.corbo;

import com.intellij.platform.lsp.api.LspIntegrationProvider;
import org.jetbrains.plugins.textmate.api.TextMateBundleProvider;
import org.jetbrains.plugins.textmate.bundles.BundleType;
import org.jetbrains.plugins.textmate.bundles.TextMateNioResourceReader;
import org.jetbrains.plugins.textmate.bundles.VSCBundleReaderKt;
import org.jetbrains.plugins.textmate.plist.JsonPlistReader;
import org.jetbrains.plugins.textmate.language.syntax.lexer.TextMateElementType;
import org.jetbrains.plugins.textmate.language.syntax.lexer.TextMateScope;

import java.nio.file.Path;
import java.util.List;
import java.util.Map;

public final class PluginTest {
    public static void main(String[] args) {
        assert new CorboBundleProvider() instanceof TextMateBundleProvider;
        assert new CorboLspProvider() instanceof LspIntegrationProvider;
        assert Toolchain.supports("crb") && Toolchain.supports("corbo");
        assert !Toolchain.supports("rs") && !Toolchain.supports(null);

        var reader = new TextMateNioResourceReader(Path.of(args[2]));
        assert BundleType.Companion.detectBundleType(reader, "textmate") == BundleType.VSCODE;
        var bundle = VSCBundleReaderKt.readVSCBundle(new JsonPlistReader(), reader);
        var grammar = bundle.readGrammars().iterator().next();
        assert grammar.getFileNameMatchers().size() == 2;
        assert grammar.getPlist().getValue().getPlistValue("scopeName").getString().equals("source.corbo");

        var highlighter = new CorboHighlighterFactory.Highlighter(CorboHighlighterFactory.Bundled.LANGUAGE);
        var lexer = highlighter.getHighlightingLexer();
        lexer.start("struct Item { value: i64; }\nfn get() { let x = Item::new(); }");
        var expectedColors = Map.of("struct", "CORBO_KEYWORD", "fn", "CORBO_KEYWORD",
            "Item", "CORBO_STRUCT", "i64", "CORBO_BUILTIN", "get", "CORBO_FUNCTION", "new", "CORBO_FUNCTION");
        int colored = 0;
        while (lexer.getTokenType() != null) {
            var key = expectedColors.get(lexer.getTokenText());
            if (key != null) {
                var keys = highlighter.getTokenHighlights(lexer.getTokenType());
                assert keys.length == 1 && key.equals(keys[0].getExternalName()) : lexer.getTokenText();
                colored++;
            }
            lexer.advance();
        }

        assert colored == 7;
        var image = new java.awt.image.BufferedImage(84, 24, java.awt.image.BufferedImage.TYPE_INT_ARGB);
        var graphics = image.createGraphics();
        GuaranteeBackground.fill(graphics, 2, 2, 80, 20);
        graphics.dispose();
        assert image.getRGB(42, 12) == 0xFF20473E;
        assert image.getRGB(2, 2) == 0 && image.getRGB(81, 21) == 0;
        assert image.getRGB(1, 12) == 0 && image.getRGB(82, 12) == 0;

        lexer.start("""
            fn get(self) T from self.x {}
            fn index(self, i: usize) T
                leaves self - .data[i] {}
            new(value: T) inherits value {}
            fn join(self) T: drops required {}
            fn from(required: T) { let drops = Parser::from(required); }
            """);
        var keywords = List.of("from", "leaves", "inherits", "drops", "required");
        var contracts = new java.util.ArrayList<String>();
        while (lexer.getTokenType() != null) {
            if (keywords.contains(lexer.getTokenText())) {
                var keys = highlighter.getTokenHighlights(lexer.getTokenType());
                if (keys.length == 1 && keys[0].getExternalName().equals("CORBO_CONTRACT")) {
                    contracts.add(lexer.getTokenText());
                }
            }
            lexer.advance();
        }
        assert contracts.equals(keywords) : contracts;

        for (String primitive : List.of("bool", "char", "str", "i8", "i16", "i32", "i64", "isize",
                                        "u8", "u16", "u32", "u64", "usize", "f32", "f64")) {
            lexer.start(primitive);
            var keys = highlighter.getTokenHighlights(lexer.getTokenType());
            assert keys.length == 1 && keys[0].getExternalName().equals("CORBO_BUILTIN") : primitive;
        }
        assert highlighter.getTokenHighlights(new TextMateElementType(new TextMateScope(null, null))).length == 0;

        var colors = new CorboLspProvider.Colors();
        for (var modifiers : List.of(List.<String>of(), List.of("declaration"))) {
            assert colors.getTextAttributesKey("function", modifiers).getExternalName().equals("CORBO_FUNCTION");
            assert colors.getTextAttributesKey("method", modifiers).getExternalName().equals("CORBO_FUNCTION");
            assert colors.getTextAttributesKey("enumMember", modifiers).getExternalName().equals("CORBO_CONSTANT");
            assert colors.getTextAttributesKey("property", modifiers).getExternalName().equals("CORBO_IDENTIFIER");
            assert colors.getTextAttributesKey("type", modifiers).getExternalName().equals("CORBO_BUILTIN");
            assert colors.getTextAttributesKey("struct", modifiers).getExternalName().equals("CORBO_STRUCT");
        }
        assert !colors.getTextAttributesKey("variable", List.of()).getExternalName().equals("CORBO_STRUCT");

        Path home = Path.of(args[0]);
        Path binary = home.resolve(".cargo/bin").resolve(args[1]);
        var expected = List.of(binary.toString(), "lsp", "--stdio");
        assert Toolchain.command(Map.of(), home).equals(expected);
        assert Toolchain.command(Map.of("CORBOC", binary.toString()), home.resolve("empty")).equals(expected);
        assert Toolchain.command(Map.of("PATH", binary.getParent().toString()), home.resolve("empty")).equals(expected);
        for (var env : List.of(Map.of("PATH", "."), Map.of("CORBOC", "relative/path"))) {
            try {
                Toolchain.command(env, home.resolve("empty"));
                throw new AssertionError("Unexpected project-relative compiler");
            } catch (IllegalArgumentException expectedError) {
                // Refuse to launch a workspace executable.
            }
        }
        Toolchain.command(System.getenv(), Path.of(System.getProperty("user.home"))).forEach(System.out::println);
    }
}
