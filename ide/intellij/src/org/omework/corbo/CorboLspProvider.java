package org.omework.corbo;

import com.intellij.execution.ExecutionException;
import com.intellij.execution.configurations.GeneralCommandLine;
import com.intellij.ide.trustedProjects.TrustedProjects;
import com.intellij.psi.PsiFile;
import com.intellij.openapi.editor.colors.TextAttributesKey;
import com.intellij.openapi.project.Project;
import com.intellij.openapi.vfs.VirtualFile;
import com.intellij.platform.lsp.api.LspIntegrationProvider;
import com.intellij.platform.lsp.api.ProjectWideLspClientDescriptor;
import com.intellij.platform.lsp.api.customization.LspCustomization;
import com.intellij.platform.lsp.api.customization.LspSemanticTokensSupport;
import com.intellij.util.EnvironmentUtil;

import java.nio.file.Path;
import java.util.List;

/** IntelliJ owns process lifetime, document synchronization and restart. */
public final class CorboLspProvider implements LspIntegrationProvider {
    @Override
    public void fileOpened(Project project, VirtualFile file, LspClientStarter starter) {
        if (supports(file) && TrustedProjects.isProjectTrusted(project)) {
            starter.ensureClientStarted(new Descriptor(project));
        }
    }

    private static boolean supports(VirtualFile file) {
        return file.isInLocalFileSystem() && !file.isDirectory() && Toolchain.supports(file.getExtension());
    }

    static final class Colors extends LspSemanticTokensSupport {
        @Override
        public boolean shouldAskServerForSemanticTokens(PsiFile file) {
            var virtualFile = file.getVirtualFile();
            return virtualFile != null && supports(virtualFile);
        }

        @Override
        public TextAttributesKey getTextAttributesKey(String type, List<String> modifiers) {
            // Match the syntax palette when corboc resolves an identifier.
            return switch (type) {
                case "struct", "enum", "typeParameter" -> CorboHighlighterFactory.STRUCT;
                case "type" -> CorboHighlighterFactory.BUILTIN; // corboc primitive
                case "function", "method" -> CorboHighlighterFactory.FUNCTION;
                case "enumMember" -> CorboHighlighterFactory.VALUE;
                case "property", "parameter", "namespace" -> CorboHighlighterFactory.NAME;
                default -> super.getTextAttributesKey(type, modifiers);
            };
        }
    }

    private static final class Descriptor extends ProjectWideLspClientDescriptor {
        private final LspCustomization customization = new LspCustomization() {
            private final Colors colors = new Colors();

            @Override
            public Colors getSemanticTokensCustomizer() {
                return colors;
            }
        };

        Descriptor(Project project) {
            super(project, "Corbo");
        }

        @Override
        public boolean isSupportedFile(VirtualFile file) {
            return supports(file);
        }

        @Override
        public String getLanguageId(VirtualFile file) {
            return "corbo";
        }

        @Override
        public LspCustomization getLspCustomization() {
            return customization;
        }

        @Override
        public GeneralCommandLine createCommandLine() throws ExecutionException {
            try {
                var env = EnvironmentUtil.getEnvironmentMap();
                var command = new GeneralCommandLine(Toolchain.command(env, Path.of(System.getProperty("user.home"))));
                String base = getProject().getBasePath();
                if (base != null) command.withWorkingDirectory(Path.of(base));
                String stdlib = env.get("CORBO_STDLIB_DIR");
                if (stdlib != null && !stdlib.isBlank()) command.withParameters("--stdlib-dir", stdlib);
                return command;
            } catch (IllegalArgumentException ex) {
                throw new ExecutionException(ex.getMessage(), ex);
            }
        }
    }
}
