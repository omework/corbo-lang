package org.omework.corbo;

import java.io.File;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.Map;
import java.util.regex.Pattern;

/** Resolve tools from user settings only. Never search the workspace or a relative PATH entry. */
final class Toolchain {
    private Toolchain() {}

    static boolean supports(String extension) {
        return "crb".equals(extension) || "corbo".equals(extension);
    }

    static List<String> command(Map<String, String> env, Path home) {
        Path executable = compiler(env, home);
        // corboc discovers its matching share/corbo/stdlib/src or uses CORBO_STDLIB_DIR.
        return List.of(executable.toString(), "lsp", "--stdio");
    }

    private static Path compiler(Map<String, String> env, Path home) {
        String override = env.get("CORBOC");
        if (override != null && !override.isBlank()) {
            Path path = Path.of(override);
            if (usable(path)) return path;
            throw new IllegalArgumentException("CORBOC must be the absolute path to the corboc executable.");
        }
        String binary = File.separatorChar == '\\' ? "corboc.exe" : "corboc";
        String cargo = env.get("CARGO_HOME");
        Path root = cargo == null || cargo.isBlank() ? home.resolve(".cargo") : Path.of(cargo);
        Path installed = root.resolve("bin").resolve(binary);
        if (usable(installed)) return installed;
        for (String dir : env.getOrDefault("PATH", "").split(Pattern.quote(File.pathSeparator))) {
            Path path = Path.of(dir).resolve(binary);
            if (usable(path)) return path;
        }
        throw new IllegalArgumentException("Install corboc or set CORBOC to its absolute path and restart the IDE.");
    }

    private static boolean usable(Path path) {
        return path.isAbsolute() && Files.isRegularFile(path) && Files.isExecutable(path);
    }
}
