package dev.nova.bridge;

import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import net.fabricmc.loader.api.FabricLoader;
import net.minecraft.client.Minecraft;

import java.util.ArrayList;
import java.util.List;
import java.util.Set;
import java.util.TreeSet;
import java.util.concurrent.TimeUnit;
import java.util.function.Supplier;
import java.util.regex.Pattern;

/** What NOVA can ask for. Everything touching the game runs on Minecraft's client thread. */
final class Commands {
    private static final Pattern BLOCK_ID = Pattern.compile("[a-z0-9_.-]+:[a-z0-9_./-]+");
    private static final Pattern PLAYER = Pattern.compile("[A-Za-z0-9_]{1,16}");
    private static final int MAX_COUNT = 2304; // 36 stacks

    /** The job NOVA started, to report progress (null when none). */
    private static volatile Job job;

    record Job(String kind, Set<String> ids, int target, int before, long startedAt) {}

    private Commands() {}

    static JsonObject handle(JsonObject request) throws Exception {
        String cmd = request.has("cmd") ? request.get("cmd").getAsString() : "";
        return switch (cmd) {
            case "state" -> onClient(Commands::state);
            case "scan" -> onClient(() -> {
                requireWorld();
                return Game.scan(Minecraft.getInstance(), integer(request, "radius", 32));
            });
            case "chop" -> onClient(() -> chop(integer(request, "radius", 32), integer(request, "maxTrees", 50)));
            case "mine" -> onClient(() -> mine(request));
            case "goto" -> onClient(() -> {
                String target = request.has("y") && !request.get("y").isJsonNull()
                    ? integer(request, "x", 0) + " " + integer(request, "y", 0) + " " + integer(request, "z", 0)
                    : integer(request, "x", 0) + " " + integer(request, "z", 0);
                return command("goto", "goto " + target);
            });
            case "follow" -> onClient(() -> {
                String name = text(request, "player");
                if (!PLAYER.matcher(name).matches()) {
                    return Server.error("not a player name");
                }
                return command("follow", "follow player " + name);
            });
            case "farm" -> onClient(() -> command("farm", "farm " + Math.max(4, Math.min(integer(request, "radius", 32), 128))));
            case "explore" -> onClient(() -> command("explore", "explore"));
            case "stop" -> onClient(Commands::stop);
            case "craft" -> {
                // A paused singleplayer world doesn't answer inventory clicks.
                onClient(() -> {
                    requireWorld();
                    Hud.keepRunning(true);
                    Game.resume(Minecraft.getInstance());
                    return null;
                });
                try {
                    Thread.sleep(150);
                    yield Crafting.craft(text(request, "item").toLowerCase(), Math.max(1, Math.min(integer(request, "count", 1), 256)));
                } finally {
                    onClient(() -> {
                        if (job == null) {
                            Hud.keepRunning(false);
                        }
                        return null;
                    });
                }
            }
            case "resume" -> onClient(() -> {
                JsonObject answer = ok();
                Minecraft mc = Minecraft.getInstance();
                // Keeps running while NOVA works with it; the player's own setting comes back after.
                Hud.keepRunning(true);
                answer.addProperty("resumed", Game.resume(mc));
                return answer;
            });
            case "release" -> onClient(() -> {
                if (job == null) {
                    Hud.keepRunning(false);
                }
                return ok();
            });
            case "hud" -> onClient(() -> {
                Hud.show(text(request, "text"), request.has("chat") && request.get("chat").getAsBoolean());
                return ok();
            });

            default -> Server.error("unknown command " + cmd);
        };
    }

    private static <T> T onClient(Supplier<T> work) throws Exception {
        return Minecraft.getInstance().submit(work).get(8, TimeUnit.SECONDS);
    }

    static boolean baritone() {
        return FabricLoader.getInstance().isModLoaded("baritone");
    }

    private static void requireWorld() {
        Minecraft mc = Minecraft.getInstance();
        if (mc.player == null || mc.level == null) {
            throw new IllegalStateException("not in a world");
        }
    }

    private static JsonObject ok() {
        JsonObject answer = new JsonObject();
        answer.addProperty("ok", true);
        return answer;
    }

    private static int integer(JsonObject request, String key, int fallback) {
        JsonElement value = request.get(key);
        return value == null || value.isJsonNull() ? fallback : (int) Math.round(value.getAsDouble());
    }

    private static String text(JsonObject request, String key) {
        JsonElement value = request.get(key);
        return value == null || value.isJsonNull() ? "" : value.getAsString().trim();
    }

    private static JsonObject state() {
        Minecraft mc = Minecraft.getInstance();
        JsonObject state = Game.state(mc);
        JsonObject baritone = new JsonObject();
        baritone.addProperty("installed", baritone());
        boolean active = false;
        if (baritone() && mc.player != null) {
            BaritoneLink.describe(baritone);
            active = baritone.get("active").getAsBoolean();
        }
        state.add("baritone", baritone);
        Job current = job;
        if (current != null && mc.player != null) {
            JsonObject progress = new JsonObject();
            progress.addProperty("kind", current.kind());
            progress.addProperty("target", current.target());
            progress.addProperty("collected", Math.max(0, held(current.ids()) - current.before()));
            progress.addProperty("seconds", (System.currentTimeMillis() - current.startedAt()) / 1000);
            progress.addProperty("running", active);
            state.add("job", progress);
            if (!active && baritone()) {
                BaritoneLink.restoreSettings();
                Hud.keepRunning(false);
            }
        }
        return state;
    }

    /** How many of these items the player carries (log blocks and their items share ids). */
    private static int held(Set<String> ids) {
        var counts = Game.counts(Minecraft.getInstance().player);
        int sum = 0;
        for (String id : ids) {
            sum += counts.getOrDefault(id, 0);
        }
        return sum;
    }

    private static JsonObject needBaritone() {
        return Server.error("Baritone is not installed in this Minecraft profile");
    }

    /** Fells the trees within the radius (nearest first): Baritone mines exactly that many of their logs. */
    private static JsonObject chop(int radius, int maxTrees) {
        requireWorld();
        if (!baritone()) {
            return needBaritone();
        }
        Minecraft mc = Minecraft.getInstance();
        List<Game.Group> trees = new ArrayList<>();
        for (Game.Group group : Game.logGroups(mc, radius)) {
            if (group.tree() && trees.size() < Math.max(1, maxTrees)) {
                trees.add(group);
            }
        }
        if (trees.isEmpty()) {
            JsonObject answer = Server.error("no trees within " + Math.min(radius, Game.MAX_RADIUS) + " blocks");
            answer.addProperty("noTrees", true);
            return answer;
        }
        Set<String> ids = new TreeSet<>();
        int logs = 0;
        for (Game.Group tree : trees) {
            ids.addAll(tree.ids());
            logs += tree.logs();
        }
        Game.resume(mc);
        Hud.keepRunning(true);
        int before = held(ids);
        BaritoneLink.mine(Math.min(logs, MAX_COUNT), ids.toArray(String[]::new), true);
        job = new Job("chop", ids, logs, before, System.currentTimeMillis());
        JsonObject answer = ok();
        answer.addProperty("trees", trees.size());
        answer.addProperty("logs", logs);
        JsonArray list = new JsonArray();
        ids.forEach(list::add);
        answer.add("ids", list);
        return answer;
    }

    private static JsonObject mine(JsonObject request) {
        requireWorld();
        if (!baritone()) {
            return needBaritone();
        }
        Set<String> ids = new TreeSet<>();
        if (request.has("blocks")) {
            for (JsonElement block : request.getAsJsonArray("blocks")) {
                String id = block.getAsString().trim().toLowerCase();
                if (!id.contains(":")) {
                    id = "minecraft:" + id;
                }
                if (!BLOCK_ID.matcher(id).matches()) {
                    return Server.error("not a block id: " + id);
                }
                ids.add(id);
            }
        }
        if (ids.isEmpty() || ids.size() > 16) {
            return Server.error("give 1 to 16 block ids");
        }
        int count = Math.max(1, Math.min(integer(request, "count", 64), MAX_COUNT));
        Game.resume(Minecraft.getInstance());
        Hud.keepRunning(true);
        BaritoneLink.mine(count, ids.toArray(String[]::new), false);
        job = new Job("mine", ids, count, held(ids), System.currentTimeMillis());
        JsonObject answer = ok();
        answer.addProperty("count", count);
        return answer;
    }

    private static JsonObject command(String kind, String command) {
        requireWorld();
        if (!baritone()) {
            return needBaritone();
        }
        Game.resume(Minecraft.getInstance());
        Hud.keepRunning(true);
        if (!BaritoneLink.execute(command)) {
            return Server.error("Baritone did not take: " + command);
        }
        job = new Job(kind, Set.of(), 0, 0, System.currentTimeMillis());
        return ok();
    }

    private static JsonObject stop() {
        job = null;
        Hud.keepRunning(false);
        if (baritone() && Minecraft.getInstance().player != null) {
            BaritoneLink.stop();
        }
        return ok();
    }
}
