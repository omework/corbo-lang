package org.omework.corbo;

import com.intellij.lang.folding.LanguageFolding;
import com.intellij.openapi.application.ApplicationStarter;
import com.intellij.openapi.application.ReadAction;
import com.intellij.openapi.editor.impl.DocumentImpl;
import com.intellij.openapi.project.ProjectManager;
import com.intellij.psi.PsiFileFactory;
import com.intellij.openapi.editor.colors.EditorColorsManager;
import com.intellij.openapi.editor.highlighter.EditorHighlighterFactory;
import com.intellij.openapi.fileTypes.FileTypeManager;
import com.intellij.testFramework.LightVirtualFile;

import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.Map;
import java.util.HashSet;
import java.util.HashMap;
import com.intellij.openapi.editor.colors.EditorColorsScheme;
import com.intellij.openapi.editor.colors.impl.EditorColorsSchemeImpl;
import com.intellij.openapi.util.JDOMUtil;

/** Test-only headless starter. Exercise the read-back step used to open an editor tab. */
public final class EditorTest implements ApplicationStarter {
    private static final List<String> CONTRACTS = List.of("from", "leaves", "inherits", "drops", "required");

    @Override public boolean isHeadless() { return true; }

    @Override public void main(List<String> args) {
        try {
            var sample = """
                struct Item { x: i64; }
                alias new = !auto new;
                enum Mode { Ready }
                if m is Mode::Ready { guarantee(true); }
                return if m is not Mode::Ready;
                fn index(self, i: read usize) T
                    leaves self - .data[i] { return self.data[i]; }
                fn first(self) T from self.x { return self.x; }
                new(source: Input) inherits source {}
                fn join(self) T: drops required {}
                fn get() { let x = Item::new(); let n = 42; let s = "abc"; } // sample""";
            var colors = EditorColorsManager.getInstance();
            var darcula = colors.getScheme("Darcula");
            var islands = colors.getScheme("Islands Dark");
            // Headless startup may omit UI themes. Load this IDE's real scheme in that case.
            if (islands == null) {
                var loaded = new EditorColorsSchemeImpl(darcula);
                loaded.readExternal(JDOMUtil.load(EditorTest.class, "/themes/islands/IslandSchemeDark.xml"));
                islands = loaded;
            }
            var dark = new HashMap<>(Map.of("struct", 0xCF8E6D, "i64", 0xCF8E6D, "Item", 0xBCBEC4,
                "x", 0xBCBEC4, "get", 0x56A8F5, "new", 0x56A8F5, "Ready", 0xC77DBB,
                "42", 0x2AACB8, "abc", 0x6AAB73, "// sample", 0x7A7E85));
            var light = new HashMap<>(Map.of("Item", 0x36383D, "i64", 0x95451D));
            for (var word : List.of("is", "is not")) {
                dark.put(word, 0xF5CE78);
                light.put(word, 0x895C00);
            }
            dark.put("!auto", 0xCF8E6D);
            light.put("!auto", 0x95451D);
            dark.put("guarantee", 0x80D7C6);
            light.put("guarantee", 0x80D7C6);
            for (var keyword : CONTRACTS) {
                dark.put(keyword, 0xF07178);
                light.put(keyword, 0xB33240);
            }
            for (var name : List.of("item.crb", "item.corbo")) {
                highlight(name, sample, darcula, dark);
                highlight(name, sample, islands, dark);
                highlight(name, sample, colors.getScheme("Default"), light);
                ReadAction.run(() -> checkFolding(name));
            }
            com.intellij.openapi.application.ApplicationManager.getApplication().invokeAndWait(EditorTest::checkBadge);
            for (var arg : args.subList(1, args.size())) {
                var path = Path.of(arg);
                highlight(path.getFileName().toString(), Files.readString(path), islands, Map.of());
            }
            System.out.println("Corbo editor checks passed.");
            System.exit(0);
        } catch (Throwable failure) {
            failure.printStackTrace();
            System.exit(1);
        }
    }

    private static void checkBadge() {
        var type = FileTypeManager.getInstance().getFileTypeByFileName("test.crb");
        var file = new LightVirtualFile("test.crb", type, "guarantee(ok); // guarantee");
        var doc = com.intellij.openapi.fileEditor.FileDocumentManager.getInstance().getDocument(file);
        var factory = com.intellij.openapi.editor.EditorFactory.getInstance();
        var editor = factory.createEditor(doc, null, file, false);
        try {
            var image = new java.awt.image.BufferedImage(600, 80, java.awt.image.BufferedImage.TYPE_INT_ARGB);
            var graphics = image.createGraphics();
            graphics.setClip(0, 0, image.getWidth(), image.getHeight());
            for (var marker : editor.getMarkupModel().getAllHighlighters()) {
                var renderer = marker.getCustomRenderer();
                if (renderer != null) renderer.paint(editor, marker, graphics);
            }
            graphics.dispose();
            var end = editor.offsetToXY("guarantee".length());
            int mid = end.y + editor.getLineHeight() / 2;
            if (image.getRGB(end.x / 2, mid) != 0xFF20473E || image.getRGB(end.x, mid) != 0 ||
                    image.getRGB(editor.offsetToXY(20).x, mid) != 0) {
                throw new AssertionError("Expected rounded fill only on the guarantee token");
            }
            System.out.println("Corbo guarantee renderer passed.");
        } finally {
            factory.releaseEditor(editor);
        }
    }

    private static void checkFolding(String name) {
        var type = FileTypeManager.getInstance().getFileTypeByFileName(name);
        var project = ProjectManager.getInstance().getDefaultProject();
        var text = """
            struct Item {
                new() {
                    let s = "}";
                    if true {
                        let c = '{'; // }
                    }
                    if false {}
                }
            }
            fn incomplete() {
            """;
        var psi = PsiFileFactory.getInstance(project).createFileFromText(name, type, text);
        var builder = LanguageFolding.INSTANCE.forLanguage(psi.getLanguage());
        if (!"Corbo".equals(psi.getLanguage().getID()) || builder == null) {
            throw new AssertionError("No Corbo folding for " + psi.getLanguage());
        }
        var document = new DocumentImpl(text);
        var regions = LanguageFolding.buildFoldingDescriptors(builder, psi, document, false);
        var pairs = new java.util.HashSet<String>();
        for (var region : regions) {
            var range = region.getRange();
            if (!"{…}".equals(region.getPlaceholderText()) || builder.isCollapsedByDefault(region)) {
                throw new AssertionError(region);
            }
            pairs.add(document.getLineNumber(range.getStartOffset()) + "-" +
                      document.getLineNumber(range.getEndOffset() - 1));
        }
        if (regions.length != 3 || !pairs.equals(java.util.Set.of("0-8", "1-7", "3-5"))) {
            throw new AssertionError(pairs);
        }
        System.out.println("Nested folding passed for " + name);
    }

    private static void highlight(String name, String text, EditorColorsScheme scheme, Map<String, Integer> expected) {
        var type = FileTypeManager.getInstance().getFileTypeByFileName(name);
        if (!"Corbo".equals(type.getName()) || type.getIcon() == null) throw new AssertionError(name);
        var file = new LightVirtualFile(name, type, text);
        var editor = EditorHighlighterFactory.getInstance().createEditorHighlighter(file, scheme, null);
        editor.setText(text);
        var missing = new HashSet<>(expected.keySet());
        int end = 0, items = 0;
        for (var token = editor.createIterator(0); !token.atEnd(); token.advance()) {
            if (token.getStart() != end || token.getEnd() <= end) throw new AssertionError(name);
            // 0.1.1 crashed here when the default storage looked up token index -1.
            var color = token.getTextAttributes().getForegroundColor();
            end = token.getEnd();
            var word = text.substring(token.getStart(), end);
            if (word.equals("guarantee") && (token.getTextAttributesKeys() == null ||
                    !token.getTextAttributesKeys()[0].getExternalName().equals("CORBO_GUARANTEE"))) {
                throw new AssertionError("Missing keyword background key");
            }
            int rgb = color == null ? -1 : color.getRGB() & 0xFFFFFF;
            // The lexer may include the closing quote with the string content.
            if (expected.containsKey("abc") && word.contains("abc")) word = "abc";
            if (expected.containsKey(word)) {
                if (rgb != expected.get(word)) throw new AssertionError(scheme.getName() + " " + word + " " + color);
                if ((word.equals("Ready") || CONTRACTS.contains(word))
                        && token.getTextAttributes().getFontType() != java.awt.Font.ITALIC) {
                    throw new AssertionError("Expected italic " + word);
                }
                if (word.equals("Item")) items++;
                missing.remove(word);
            }
        }
        if (end != text.length() || !missing.isEmpty() || (!expected.isEmpty() && items != 2)) {
            throw new AssertionError(name + " missing " + missing);
        }
        System.out.println("Highlighted " + name + " in " + scheme.getName());
    }
}
