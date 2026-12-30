package org.omework.corbo;

import com.intellij.openapi.editor.Editor;
import com.intellij.openapi.editor.event.EditorFactoryEvent;
import com.intellij.openapi.editor.event.EditorFactoryListener;
import com.intellij.openapi.editor.markup.CustomHighlighterRenderer;
import com.intellij.openapi.editor.markup.HighlighterLayer;
import com.intellij.openapi.editor.markup.HighlighterTargetArea;
import com.intellij.openapi.editor.markup.RangeHighlighter;
import com.intellij.openapi.util.Key;

import java.awt.Color;
import java.awt.Graphics;
import java.awt.Graphics2D;
import java.awt.Point;
import java.awt.RenderingHints;

/** Paint behind the existing glyphs without inserting inlays or shifting the caret. */
public final class GuaranteeBackground implements EditorFactoryListener, CustomHighlighterRenderer {
    private static final Key<RangeHighlighter> MARKER = Key.create("corbo.guarantee.background");
    private static final Color FILL = new Color(0x20473E);

    @Override public void editorCreated(EditorFactoryEvent event) {
        var editor = event.getEditor();
        // The document is associated before the editor receives its virtual file.
        var file = com.intellij.openapi.fileEditor.FileDocumentManager.getInstance().getFile(editor.getDocument());
        if (file == null || file.getFileType() != CorboFileType.INSTANCE) return;

        // A single editor-local renderer follows edits, including an initially empty file.
        var marker = editor.getMarkupModel().addRangeHighlighter(0, editor.getDocument().getTextLength(),
            HighlighterLayer.ADDITIONAL_SYNTAX, null, HighlighterTargetArea.EXACT_RANGE);
        marker.setGreedyToLeft(true);
        marker.setGreedyToRight(true);
        marker.setCustomRenderer(this);
        editor.putUserData(MARKER, marker);
    }

    @Override public void editorReleased(EditorFactoryEvent event) {
        var editor = event.getEditor();
        var marker = editor.getUserData(MARKER);
        if (marker != null) {
            marker.dispose();
            editor.putUserData(MARKER, null);
        }
    }

    @Override public void paint(Editor editor, RangeHighlighter marker, Graphics graphics) {
        var clip = graphics.getClipBounds();
        var document = editor.getDocument();
        int first = editor.xyToLogicalPosition(new Point(0, clip.y)).line;
        if (first >= document.getLineCount()) return;
        int last = editor.xyToLogicalPosition(new Point(0, clip.y + clip.height)).line;
        int start = document.getLineStartOffset(first);
        int end = document.getLineEndOffset(Math.min(last, document.getLineCount() - 1));
        var selection = editor.getSelectionModel();
        var tokens = editor.getHighlighter().createIterator(start);
        for (; !tokens.atEnd() && tokens.getStart() < end; tokens.advance()) {
            var keys = tokens.getTextAttributesKeys();
            if (keys == null || keys.length != 1 || keys[0] != CorboHighlighterFactory.GUARANTEE) continue;
            int a = tokens.getStart(), b = tokens.getEnd();
            if (editor.getFoldingModel().isOffsetCollapsed(a)) continue;
            if (selection.hasSelection() && selection.getSelectionStart() < b && selection.getSelectionEnd() > a) continue;
            var left = editor.offsetToXY(a, true, false);
            var right = editor.offsetToXY(b, false, true);
            if (left.y != right.y || left.x >= right.x) continue;
            fill(graphics, left.x, left.y, right.x - left.x, editor.getLineHeight());
        }
    }

    static void fill(Graphics graphics, int x, int y, int width, int height) {
        var g = (Graphics2D) graphics.create();
        try {
            g.setRenderingHint(RenderingHints.KEY_ANTIALIASING, RenderingHints.VALUE_ANTIALIAS_ON);
            g.setColor(FILL);
            g.fillRoundRect(x, y, width, height, 8, 8);
        } finally {
            g.dispose();
        }
    }
}
