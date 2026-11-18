package dev.nova.bridge;

import com.google.gson.Gson;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import net.fabricmc.loader.api.FabricLoader;

import java.io.BufferedReader;
import java.io.IOException;
import java.io.InputStreamReader;
import java.io.OutputStream;
import java.net.InetAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.security.MessageDigest;
import java.security.SecureRandom;
import java.util.HexFormat;

/**
 * One JSON line in, one JSON line out, per connection, on 127.0.0.1. Requests carry the key
 * from config/nova-bridge.json; the rest of the PC (and the network) can't use the bridge.
 */
final class Server {
    private static final int MAX_REQUEST = 16 * 1024;
    private static final Gson GSON = new Gson();

    private Server() {}

    static void start() throws IOException {
        byte[] secret = new byte[32];
        new SecureRandom().nextBytes(secret);
        String token = HexFormat.of().formatHex(secret);
        ServerSocket socket = new ServerSocket(0, 8, InetAddress.getLoopbackAddress());
        writeConfig(socket.getLocalPort(), token);

        Thread thread = new Thread(() -> {
            while (!socket.isClosed()) {
                try {
                    Socket client = socket.accept();
                    Thread worker = new Thread(() -> serve(client, token), "NOVA Bridge request");
                    worker.setDaemon(true);
                    worker.start();
                } catch (IOException e) {
                    // Keep listening; a broken connection is the client's problem.
                }
            }
        }, "NOVA Bridge");
        thread.setDaemon(true);
        thread.start();
        System.out.println("[NOVA Bridge] Listening on 127.0.0.1:" + socket.getLocalPort());
    }

    /**
     * Where NOVA finds the port and the key: in this game's config folder, and in one fixed place
     * per running game (~/.nova/minecraft/&lt;pid&gt;.json), so NOVA connects whatever launcher started
     * the game. Written atomically, so NOVA never reads half a file; the fixed one goes at exit.
     */
    private static void writeConfig(int port, String token) throws IOException {
        JsonObject config = new JsonObject();
        config.addProperty("port", port);
        config.addProperty("token", token);
        config.addProperty("bridge", NovaBridge.VERSION);
        config.addProperty("minecraft", Game.minecraftVersion());
        config.addProperty("pid", ProcessHandle.current().pid());
        config.addProperty("gameDir", FabricLoader.getInstance().getGameDir().toAbsolutePath().toString());
        String json = GSON.toJson(config);
        write(FabricLoader.getInstance().getConfigDir(), "nova-bridge.json", json);
        try {
            Path registry = Path.of(System.getProperty("user.home"), ".nova", "minecraft");
            String name = ProcessHandle.current().pid() + ".json";
            write(registry, name, json);
            Runtime.getRuntime().addShutdownHook(new Thread(() -> {
                try {
                    Files.deleteIfExists(registry.resolve(name));
                } catch (IOException ignored) {
                    // NOVA skips files of games that are gone.
                }
            }));
        } catch (IOException e) {
            System.err.println("[NOVA Bridge] Could not register in ~/.nova/minecraft: " + e);
        }
    }

    private static void write(Path dir, String name, String json) throws IOException {
        Files.createDirectories(dir);
        Path temp = dir.resolve(name + ".tmp");
        Files.writeString(temp, json, StandardCharsets.UTF_8);
        Files.move(temp, dir.resolve(name), StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE);
    }

    private static void serve(Socket client, String token) {
        try (client) {
            client.setSoTimeout(10_000);
            BufferedReader reader = new BufferedReader(new InputStreamReader(client.getInputStream(), StandardCharsets.UTF_8));
            String line = readLine(reader);
            JsonObject answer;
            try {
                JsonObject request = JsonParser.parseString(line).getAsJsonObject();
                String given = request.has("token") ? request.get("token").getAsString() : "";
                if (!MessageDigest.isEqual(given.getBytes(StandardCharsets.UTF_8), token.getBytes(StandardCharsets.UTF_8))) {
                    answer = error("wrong key");
                } else {
                    answer = Commands.handle(request);
                }
            } catch (Exception e) {
                answer = error(e.getMessage() == null ? e.toString() : e.getMessage());
            }
            OutputStream out = client.getOutputStream();
            out.write((GSON.toJson(answer) + "\n").getBytes(StandardCharsets.UTF_8));
            out.flush();
        } catch (IOException ignored) {
            // The caller went away.
        }
    }

    private static String readLine(BufferedReader reader) throws IOException {
        StringBuilder line = new StringBuilder();
        int c;
        while ((c = reader.read()) != -1 && c != '\n') {
            if (line.length() >= MAX_REQUEST) {
                throw new IOException("request too long");
            }
            line.append((char) c);
        }
        return line.toString();
    }

    static JsonObject error(String message) {
        JsonObject answer = new JsonObject();
        answer.addProperty("ok", false);
        answer.addProperty("error", message);
        return answer;
    }
}
