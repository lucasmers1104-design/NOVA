package dev.nova.bridge;

import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import net.fabricmc.loader.api.FabricLoader;
import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.screens.PauseScreen;
import net.minecraft.core.BlockPos;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.tags.BlockTags;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.level.block.state.BlockState;

import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.TreeMap;
import java.util.TreeSet;

/** What NOVA can read from the game. Runs on the client thread (Commands makes sure). */
final class Game {
    static final int MAX_RADIUS = 48;
    /** Trees reach up to here above and down to here below the player's feet. */
    private static final int ABOVE = 32;
    private static final int BELOW = 12;

    private Game() {}

    static String minecraftVersion() {
        return FabricLoader.getInstance().getModContainer("minecraft").map(m -> m.getMetadata().getVersion().getFriendlyString()).orElse("?");
    }

    static String blockId(BlockState state) {
        return String.valueOf(BuiltInRegistries.BLOCK.getKey(state.getBlock()));
    }

    static String itemId(ItemStack stack) {
        return String.valueOf(BuiltInRegistries.ITEM.getKey(stack.getItem()));
    }

    /** "singleplayer" (also a world opened to LAN from here) or the server's address. */
    static String server(Minecraft mc) {
        if (mc.hasSingleplayerServer()) {
            return "singleplayer";
        }
        var data = mc.getCurrentServer();
        return data == null ? "unknown" : data.ip;
    }

    static String dimension(Minecraft mc) {
        // "ResourceKey[minecraft:dimension / minecraft:overworld]" → "minecraft:overworld"
        String key = String.valueOf(mc.level.dimension());
        int slash = key.lastIndexOf(" / ");
        return slash < 0 ? key : key.substring(slash + 3).replace("]", "");
    }

    static JsonObject state(Minecraft mc) {
        JsonObject state = new JsonObject();
        state.addProperty("ok", true);
        state.addProperty("bridge", NovaBridge.VERSION);
        state.addProperty("minecraft", minecraftVersion());
        Player player = mc.player;
        boolean inWorld = player != null && mc.level != null;
        state.addProperty("inWorld", inWorld);
        state.addProperty("screen", mc.screen == null ? null : mc.screen.getClass().getSimpleName());
        state.addProperty("paused", mc.screen instanceof PauseScreen);
        if (!inWorld) {
            return state;
        }
        state.addProperty("server", server(mc));
        state.addProperty("dimension", dimension(mc));
        JsonObject pos = new JsonObject();
        pos.addProperty("x", Math.floor(player.getX()));
        pos.addProperty("y", Math.floor(player.getY()));
        pos.addProperty("z", Math.floor(player.getZ()));
        state.add("pos", pos);
        state.addProperty("health", player.getHealth());
        state.addProperty("maxHealth", player.getMaxHealth());
        state.addProperty("food", player.getFoodData().getFoodLevel());
        state.addProperty("dead", player.isDeadOrDying());
        state.addProperty("held", player.getMainHandItem().isEmpty() ? null : itemId(player.getMainHandItem()));
        state.add("inventory", inventory(player));
        JsonArray players = new JsonArray();
        for (Player other : mc.level.players()) {
            if (other != player) {
                players.add(other.getName().getString());
            }
        }
        state.add("players", players);
        return state;
    }

    static Map<String, Integer> counts(Player player) {
        Map<String, Integer> counts = new TreeMap<>();
        var inventory = player.getInventory();
        for (int i = 0; i < inventory.getContainerSize(); i++) {
            ItemStack stack = inventory.getItem(i);
            if (!stack.isEmpty()) {
                counts.merge(itemId(stack), stack.getCount(), Integer::sum);
            }
        }
        return counts;
    }

    private static JsonObject inventory(Player player) {
        JsonObject inventory = new JsonObject();
        counts(player).forEach(inventory::addProperty);
        return inventory;
    }

    /** A connected group of logs: a tree when it touches leaves, otherwise something built. */
    record Group(BlockPos base, int logs, Set<String> ids, boolean tree, double distance) {}

    /**
     * Every group of logs around the player. Logs that touch leaves are trees (a house of
     * planks and logs has no leaves on it), so NOVA can leave built things alone.
     */
    static List<Group> logGroups(Minecraft mc, int radius) {
        Player player = mc.player;
        var level = mc.level;
        BlockPos feet = player.blockPosition();
        int r = Math.max(1, Math.min(radius, MAX_RADIUS));
        Set<Long> logs = new HashSet<>();
        BlockPos.MutableBlockPos cursor = new BlockPos.MutableBlockPos();
        for (int x = -r; x <= r; x++) {
            for (int z = -r; z <= r; z++) {
                if (x * x + z * z > r * r) {
                    continue;
                }
                for (int y = -BELOW; y <= ABOVE; y++) {
                    cursor.set(feet.getX() + x, feet.getY() + y, feet.getZ() + z);
                    if (level.getBlockState(cursor).is(BlockTags.LOGS)) {
                        logs.add(cursor.asLong());
                    }
                }
            }
        }
        List<Group> groups = new ArrayList<>();
        Set<Long> seen = new HashSet<>();
        for (long start : logs) {
            if (!seen.add(start)) {
                continue;
            }
            ArrayDeque<Long> queue = new ArrayDeque<>();
            queue.add(start);
            BlockPos lowest = BlockPos.of(start);
            int count = 0;
            boolean leaves = false;
            Set<String> ids = new TreeSet<>();
            while (!queue.isEmpty()) {
                BlockPos pos = BlockPos.of(queue.poll());
                count++;
                ids.add(blockId(level.getBlockState(pos)));
                if (pos.getY() < lowest.getY()) {
                    lowest = pos;
                }
                for (int dx = -1; dx <= 1; dx++) {
                    for (int dy = -1; dy <= 1; dy++) {
                        for (int dz = -1; dz <= 1; dz++) {
                            if (dx == 0 && dy == 0 && dz == 0) {
                                continue;
                            }
                            BlockPos next = pos.offset(dx, dy, dz);
                            long key = next.asLong();
                            if (logs.contains(key)) {
                                if (seen.add(key)) {
                                    queue.add(key);
                                }
                            } else if (!leaves && level.getBlockState(next).is(BlockTags.LEAVES)) {
                                leaves = true;
                            }
                        }
                    }
                }
            }
            double distance = Math.sqrt(lowest.distSqr(feet));
            groups.add(new Group(lowest, count, ids, leaves, distance));
        }
        groups.sort((a, b) -> Double.compare(a.distance(), b.distance()));
        return groups;
    }

    static JsonObject scan(Minecraft mc, int radius) {
        List<Group> groups = logGroups(mc, radius);
        JsonObject answer = new JsonObject();
        answer.addProperty("ok", true);
        answer.addProperty("radius", Math.min(radius, MAX_RADIUS));
        JsonArray trees = new JsonArray();
        int treeLogs = 0;
        int builtLogs = 0;
        Map<String, Integer> builtIds = new HashMap<>();
        for (Group group : groups) {
            if (group.tree()) {
                treeLogs += group.logs();
                if (trees.size() < 40) {
                    JsonObject tree = new JsonObject();
                    tree.addProperty("x", group.base().getX());
                    tree.addProperty("y", group.base().getY());
                    tree.addProperty("z", group.base().getZ());
                    tree.addProperty("logs", group.logs());
                    tree.addProperty("distance", Math.round(group.distance()));
                    JsonArray ids = new JsonArray();
                    group.ids().forEach(ids::add);
                    tree.add("ids", ids);
                    trees.add(tree);
                }
            } else {
                builtLogs += group.logs();
                for (String id : group.ids()) {
                    builtIds.merge(id, group.logs(), Integer::sum);
                }
            }
        }
        answer.addProperty("treeCount", groups.stream().filter(Group::tree).count());
        answer.addProperty("treeLogs", treeLogs);
        answer.add("trees", trees);
        answer.addProperty("builtLogs", builtLogs);
        JsonObject built = new JsonObject();
        builtIds.forEach(built::addProperty);
        answer.add("builtIds", built);
        return answer;
    }

    /** Closes the pause menu Minecraft opens when it loses focus, so Baritone can move. */
    static boolean resume(Minecraft mc) {
        if (mc.screen instanceof PauseScreen) {
            mc.setScreen(null);
            return true;
        }
        return false;
    }
}
