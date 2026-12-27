package org.omework.corbo;

import com.intellij.ide.plugins.PluginManagerCore;
import com.intellij.openapi.extensions.PluginId;
import org.jetbrains.plugins.textmate.api.TextMateBundleProvider;

import java.util.List;
import java.util.Objects;

/** TextMate reads a directory on disk, so the ZIP ships the grammar beside lib/. */
public final class CorboBundleProvider implements TextMateBundleProvider {
    @Override
    public List<PluginBundle> getBundles() {
        var plugin = Objects.requireNonNull(PluginManagerCore.getPlugin(PluginId.getId("org.omework.corbo")));
        return List.of(new PluginBundle("Corbo", plugin.getPluginPath().resolve("textmate")));
    }
}
