package org.omework.corbo;

import com.intellij.lang.ASTNode;
import com.intellij.lang.folding.FoldingBuilderEx;
import com.intellij.lang.folding.FoldingDescriptor;
import com.intellij.openapi.editor.Document;
import com.intellij.openapi.fileTypes.SyntaxHighlighterFactory;
import com.intellij.openapi.progress.ProgressManager;
import com.intellij.openapi.project.DumbAware;
import com.intellij.openapi.util.TextRange;
import com.intellij.psi.PsiElement;
import org.jetbrains.plugins.textmate.language.syntax.lexer.TextMateElementType;

import java.util.ArrayDeque;
import java.util.ArrayList;

/** Fold balanced, multiline blocks even when the file is incomplete or corboc is offline. */
public final class CorboFoldingBuilder extends FoldingBuilderEx implements DumbAware {
    @Override
    public FoldingDescriptor[] buildFoldRegions(PsiElement root, Document document, boolean quick) {
        var file = root.getContainingFile();
        if (file == null) return FoldingDescriptor.EMPTY_ARRAY;
        var highlighter = SyntaxHighlighterFactory.getSyntaxHighlighter(
            CorboFileType.INSTANCE, root.getProject(), file.getVirtualFile());
        var lexer = highlighter.getHighlightingLexer();
        var text = document.getCharsSequence();
        var open = new ArrayDeque<Integer>();
        var regions = new ArrayList<FoldingDescriptor>();
        var node = root.getNode();
        for (lexer.start(text); lexer.getTokenType() != null; lexer.advance()) {
            ProgressManager.checkCanceled();
            if (lexer.getTokenType() instanceof TextMateElementType token && isLiteralOrComment(token)) continue;
            // A TextMate token can include whitespace and several adjacent braces.
            for (int i = lexer.getTokenStart(); i < lexer.getTokenEnd(); i++) {
                char c = text.charAt(i);
                if (c == '{') open.push(i);
                if (c != '}' || open.isEmpty()) continue;
                int start = open.pop();
                if (document.getLineNumber(start) != document.getLineNumber(i)) {
                    regions.add(new FoldingDescriptor(node, new TextRange(start, i + 1), null, "{…}"));
                }
            }
        }
        return regions.toArray(FoldingDescriptor.EMPTY_ARRAY);
    }

    private static boolean isLiteralOrComment(TextMateElementType token) {
        for (var scope = token.getScope(); scope != null; scope = scope.getParent()) {
            var name = scope.getScopeName();
            if (name == null) continue;
            String value = name.toString();
            if (value.startsWith("comment.") || value.startsWith("string.")) return true;
        }
        return false;
    }

    @Override public String getPlaceholderText(ASTNode node) { return "{…}"; }
    @Override public boolean isCollapsedByDefault(ASTNode node) { return false; }
}
