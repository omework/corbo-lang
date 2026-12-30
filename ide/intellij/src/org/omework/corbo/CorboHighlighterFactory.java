package org.omework.corbo;

import com.intellij.openapi.editor.colors.TextAttributesKey;
import com.intellij.openapi.fileTypes.SyntaxHighlighter;
import com.intellij.openapi.fileTypes.SyntaxHighlighterFactory;
import com.intellij.openapi.project.Project;
import com.intellij.openapi.vfs.VirtualFile;
import com.intellij.psi.tree.IElementType;
import org.jetbrains.plugins.textmate.TextMateService;
import org.jetbrains.plugins.textmate.language.TextMateInterner;
import org.jetbrains.plugins.textmate.language.TextMateLanguageDescriptor;
import org.jetbrains.plugins.textmate.language.syntax.TextMateSyntaxTableBuilder;
import org.jetbrains.plugins.textmate.language.syntax.highlighting.TextMateHighlighter;
import org.jetbrains.plugins.textmate.language.syntax.lexer.TextMateElementType;
import org.jetbrains.plugins.textmate.language.syntax.lexer.TextMateHighlightingLexer;
import org.jetbrains.plugins.textmate.plist.JsonPlistReader;

import java.io.IOException;
import java.io.UncheckedIOException;
import java.util.Objects;

import static com.intellij.openapi.editor.DefaultLanguageHighlighterColors.*;
import static com.intellij.openapi.editor.colors.TextAttributesKey.createTextAttributesKey;

public final class CorboHighlighterFactory extends SyntaxHighlighterFactory {
    static final TextAttributesKey STRUCT = createTextAttributesKey("CORBO_STRUCT", IDENTIFIER);
    static final TextAttributesKey BUILTIN = createTextAttributesKey("CORBO_BUILTIN", KEYWORD);
    private static final TextAttributesKey IS = createTextAttributesKey("CORBO_IS", KEYWORD);
    static final TextAttributesKey GUARANTEE = createTextAttributesKey("CORBO_GUARANTEE", KEYWORD);
    private static final TextAttributesKey CONTRACT = createTextAttributesKey("CORBO_CONTRACT", KEYWORD);
    private static final TextAttributesKey WORD = createTextAttributesKey("CORBO_KEYWORD", KEYWORD);
    static final TextAttributesKey FUNCTION = createTextAttributesKey("CORBO_FUNCTION", FUNCTION_DECLARATION);

    static final TextAttributesKey NAME = createTextAttributesKey("CORBO_IDENTIFIER", IDENTIFIER);
    static final TextAttributesKey VALUE = createTextAttributesKey("CORBO_CONSTANT", CONSTANT);
    private static final TextAttributesKey NUMERIC = createTextAttributesKey("CORBO_NUMBER", NUMBER);
    private static final TextAttributesKey QUOTED = createTextAttributesKey("CORBO_STRING", STRING);
    private static final TextAttributesKey COMMENT = createTextAttributesKey("CORBO_COMMENT", LINE_COMMENT);

    @Override
    public SyntaxHighlighter getSyntaxHighlighter(Project project, VirtualFile file) {
        // Prefer the shared syntax table so native blocks can include installed C/C++ grammars.
        var language = TextMateService.getInstance().getLanguageDescriptorByExtension("crb");
        if (language == null || !"source.corbo".contentEquals(language.getRootScopeName())) {
            language = Bundled.LANGUAGE;
        }
        return new Highlighter(language);
    }

    /** Directly load the same grammar if the IDE hasn't indexed the bundle on installation. */
    static final class Bundled {
        static final TextMateLanguageDescriptor LANGUAGE = load();

        private static TextMateLanguageDescriptor load() {
            try (var stream = CorboHighlighterFactory.class.getResourceAsStream("/corbo.tmLanguage.json")) {
                var table = new TextMateSyntaxTableBuilder(new TextMateInterner() {
                    @Override public String intern(String text) { return text; }
                    @Override public void clear() {}
                });
                var scope = table.addSyntax(new JsonPlistReader().read(Objects.requireNonNull(stream).readAllBytes()));
                return Objects.requireNonNull(table.build().getLanguageDescriptor(scope));
            } catch (IOException e) {
                throw new UncheckedIOException(e);
            }
        }
    }

    static final class Highlighter extends TextMateHighlighter {
        Highlighter(TextMateLanguageDescriptor language) {
            super(new TextMateHighlightingLexer(language, 10000));
        }

        @Override
        public TextAttributesKey[] getTokenHighlights(IElementType token) {
            if (token instanceof TextMateElementType element) {
                var name = element.getScope().getScopeName();
                if (name == null) return TextAttributesKey.EMPTY_ARRAY;
                var scope = name.toString();
                // Let embedded languages retain their own scopes.
                if (!scope.endsWith(".corbo")) return super.getTokenHighlights(token);
                if (scope.equals("support.type.primitive.corbo")) return pack(BUILTIN);
                if (scope.startsWith("entity.name.type.") || scope.startsWith("support.type.")) return pack(STRUCT);
                if (scope.startsWith("entity.name.function.") || scope.startsWith("support.function.")) return pack(FUNCTION);
                if (scope.equals("keyword.other.contract.corbo")) return pack(CONTRACT);
                if (scope.equals("keyword.operator.variant.corbo")) return pack(IS);
                if (scope.equals("keyword.control.guarantee.corbo")) return pack(GUARANTEE);
                if (scope.startsWith("keyword.operator.")) return pack(OPERATION_SIGN);
                if (scope.startsWith("storage.") || scope.startsWith("keyword.") ||
                    scope.startsWith("variable.language.") || scope.startsWith("constant.language.")) return pack(WORD);
                if (scope.equals("constant.other.enum.corbo") || scope.equals("variable.other.constant.corbo")) return pack(VALUE);
                if (scope.startsWith("variable.") || scope.startsWith("entity.name.namespace.")) return pack(NAME);
                if (scope.startsWith("constant.numeric.")) return pack(NUMERIC);
                if (scope.startsWith("string.")) return pack(QUOTED);
                if (scope.startsWith("comment.")) return pack(COMMENT);
            }
            return super.getTokenHighlights(token);
        }
    }
}
