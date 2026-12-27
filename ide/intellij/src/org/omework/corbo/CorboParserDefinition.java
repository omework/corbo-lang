package org.omework.corbo;

import com.intellij.extapi.psi.PsiFileBase;
import com.intellij.openapi.fileTypes.FileType;
import com.intellij.psi.FileViewProvider;
import com.intellij.psi.PsiFile;
import com.intellij.psi.tree.IFileElementType;
import org.jetbrains.plugins.textmate.psi.TextMateParserDefinition;

/** Keep TextMate's flat file model and give IDEA a Corbo root for language services. */
public final class CorboParserDefinition extends TextMateParserDefinition {
    private static final IFileElementType FILE = new IFileElementType(CorboFileType.INSTANCE.getLanguage());

    @Override public IFileElementType getFileNodeType() { return FILE; }

    @Override
    public PsiFile createFile(FileViewProvider provider) {
        return new PsiFileBase(provider, CorboFileType.INSTANCE.getLanguage()) {
            @Override public FileType getFileType() { return CorboFileType.INSTANCE; }
            @Override public String toString() { return "Corbo: " + getName(); }
        };
    }
}
