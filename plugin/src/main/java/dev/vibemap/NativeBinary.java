package dev.vibemap;

import java.io.IOException;
import java.io.InputStream;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.HexFormat;
import java.util.Locale;
import java.util.Optional;

/**
 * Locates and extracts the bundled native daemon. Natives live in the jar at
 * {@code natives/<os>-x86_64/<binary>} and are copied to {@code plugins/VibeMAP/bin/} only when the
 * SHA-256 differs from the copy already on disk. Blocking IO: call from the supervisor thread only.
 */
public final class NativeBinary {

    /** Resolved daemon executable for this OS. */
    public record Target(String resourcePath, String fileName) {
    }

    private NativeBinary() {
    }

    /**
     * Maps an OS name (as in {@code os.name}) to the bundled native layout.
     *
     * @param osName the OS name
     * @return the target, or empty when no native exists for this OS
     */
    public static Optional<Target> forOs(String osName) {
        String os = osName.toLowerCase(Locale.ROOT);
        if (os.contains("win")) {
            return Optional.of(new Target("natives/windows-x86_64/vibemap.exe", "vibemap.exe"));
        }
        if (os.contains("linux")) {
            return Optional.of(new Target("natives/linux-x86_64/vibemap", "vibemap"));
        }
        return Optional.empty();
    }

    /**
     * @param data bytes to hash
     * @return lowercase hex SHA-256
     */
    public static String sha256(byte[] data) {
        try {
            return HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(data));
        } catch (NoSuchAlgorithmException e) {
            throw new IllegalStateException("SHA-256 unavailable", e);
        }
    }

    /**
     * Writes {@code data} to {@code target} unless an identical file is already there.
     *
     * @param data   the native binary bytes
     * @param target destination file
     * @return true when the file was (re)written
     * @throws IOException on write failure, for example when a running daemon locks the file
     */
    public static boolean installIfChanged(byte[] data, Path target) throws IOException {
        if (Files.isRegularFile(target)) {
            if (sha256(Files.readAllBytes(target)).equals(sha256(data))) {
                return false;
            }
        }
        Files.createDirectories(target.getParent());
        Path tmp = target.resolveSibling(target.getFileName() + ".tmp");
        Files.write(tmp, data);
        try {
            Files.move(tmp, target, StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE);
        } catch (IOException atomicFailed) {
            Files.move(tmp, target, StandardCopyOption.REPLACE_EXISTING);
        }
        return true;
    }

    /**
     * Reads a resource fully.
     *
     * @param in the stream (closed by this method)
     * @return the bytes
     * @throws IOException on read failure
     */
    public static byte[] readAll(InputStream in) throws IOException {
        try (InputStream s = in) {
            return s.readAllBytes();
        }
    }
}
