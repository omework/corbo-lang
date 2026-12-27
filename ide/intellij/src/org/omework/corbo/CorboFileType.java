package org.omework.corbo;

import com.intellij.lang.Language;
import com.intellij.openapi.fileTypes.LanguageFileType;
import com.intellij.openapi.util.IconLoader;

import javax.swing.Icon;

/** File recognition is independent of TextMate bundle discovery and project trust. */
public final class CorboFileType extends LanguageFileType {
    public static final CorboFileType INSTANCE = new CorboFileType();

    private CorboFileType() {
        super(new Language("Corbo") {});
    }

    @Override public String getName() { return "Corbo"; }
    @Override public String getDescription() { return "Corbo source"; }
    @Override public String getDefaultExtension() { return "crb"; }
    @Override public Icon getIcon() { return IconLoader.getIcon("/icons/corbo.svg", CorboFileType.class); }
}
