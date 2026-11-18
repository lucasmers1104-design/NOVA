package dev.nova.bridge;

import com.google.gson.JsonObject;
import net.minecraft.client.Minecraft;
import net.minecraft.core.BlockPos;
import net.minecraft.core.Direction;
import net.minecraft.core.registries.BuiltInRegistries;
import net.minecraft.tags.ItemTags;
import net.minecraft.world.InteractionHand;
import net.minecraft.world.entity.player.Player;
import net.minecraft.world.inventory.AbstractContainerMenu;
import net.minecraft.world.inventory.ClickType;
import net.minecraft.world.inventory.CraftingMenu;
import net.minecraft.world.inventory.Slot;
import net.minecraft.world.item.ItemStack;
import net.minecraft.world.phys.BlockHitResult;
import net.minecraft.world.phys.Vec3;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.TimeUnit;
import java.util.function.Predicate;
import java.util.function.Supplier;

/**
 * Crafts like a player does: ingredients into the crafting grid with normal inventory clicks,
 * the result out with a shift-click. The game (or server) works out the result, so NOVA only
 * needs the shapes. 2×2 recipes in the inventory; 3×3 at a crafting table within reach, or one
 * NOVA places from the inventory. Missing planks and sticks are crafted from logs first.
 *
 * Runs on the request thread and hands every game step to the client thread (onClient), with
 * short waits in between for the server to answer.
 */
final class Crafting {
    /** A shape: rows of letters, ' ' = empty. */
    record Recipe(String[] rows, Map<Character, String> key, int makes) {
        int width() {
            int w = 0;
            for (String row : rows) {
                w = Math.max(w, row.length());
            }
            return w;
        }

        boolean small() {
            return width() <= 2 && rows.length <= 2;
        }
    }

    private static final Map<String, Recipe> RECIPES = new LinkedHashMap<>();

    private static void add(String result, int makes, String... shapeAndKey) {
        List<String> rows = new ArrayList<>();
        Map<Character, String> key = new LinkedHashMap<>();
        for (String part : shapeAndKey) {
            if (part.length() > 2 && part.charAt(1) == '=') {
                key.put(part.charAt(0), part.substring(2));
            } else {
                rows.add(part);
            }
        }
        RECIPES.put(result, new Recipe(rows.toArray(String[]::new), key, makes));
    }

    static {
        add("crafting_table", 1, "PP", "PP", "P=planks");
        add("stick", 4, "P", "P", "P=planks");
        add("planks", 4, "L", "L=log");
        add("torch", 4, "C", "S", "C=coal", "S=minecraft:stick");
        add("chest", 1, "PPP", "P P", "PPP", "P=planks");
        add("barrel", 1, "PHP", "P P", "PHP", "P=planks", "H=slab");
        add("furnace", 1, "CCC", "C C", "CCC", "C=cobble");
        add("ladder", 3, "S S", "SSS", "S S", "S=minecraft:stick");
        add("bowl", 4, "P P", " P ", "P=planks");
        add("bread", 1, "WWW", "W=minecraft:wheat");
        add("bucket", 1, "I I", " I ", "I=minecraft:iron_ingot");
        add("shield", 1, "PIP", "PPP", " P ", "P=planks", "I=minecraft:iron_ingot");
        String[][] materials = {
            {"wooden", "planks"}, {"stone", "cobble"}, {"iron", "minecraft:iron_ingot"}, {"golden", "minecraft:gold_ingot"}, {"diamond", "minecraft:diamond"},
        };
        for (String[] m : materials) {
            String material = "M=" + m[1];
            add(m[0] + "_pickaxe", 1, "MMM", " S ", " S ", material, "S=minecraft:stick");
            add(m[0] + "_axe", 1, "MM", "MS", " S", material, "S=minecraft:stick");
            add(m[0] + "_shovel", 1, "M", "S", "S", material, "S=minecraft:stick");
            add(m[0] + "_sword", 1, "M", "M", "S", material, "S=minecraft:stick");
            add(m[0] + "_hoe", 1, "MM", " S", " S", material, "S=minecraft:stick");
        }
    }

    private Crafting() {}

    static String supported() {
        return String.join(", ", RECIPES.keySet()) + ", <holz>_planks, <holz>_door, <holz>_boat, <holz>_slab";
    }

    /** The recipe for an item id, also wood-specific ones ("oak_door", "spruce_planks"). */
    static Recipe recipe(String item) {
        String name = item.contains(":") ? item.substring(item.indexOf(':') + 1) : item;
        Recipe fixed = RECIPES.get(name);
        if (fixed != null) {
            return fixed;
        }
        String ns = item.contains(":") ? item.substring(0, item.indexOf(':') + 1) : "minecraft:";
        if (name.endsWith("_planks")) {
            String wood = name.substring(0, name.length() - "_planks".length());
            return new Recipe(new String[] {"L"}, Map.of('L', "log:" + ns + wood), 4);
        }
        if (name.endsWith("_door")) {
            String planks = ns + name.substring(0, name.length() - "_door".length()) + "_planks";
            return new Recipe(new String[] {"PP", "PP", "PP"}, Map.of('P', planks), 3);
        }
        if (name.endsWith("_boat") && !name.endsWith("chest_boat")) {
            String planks = ns + name.substring(0, name.length() - "_boat".length()) + "_planks";
            return new Recipe(new String[] {"P P", "PPP"}, Map.of('P', planks), 1);
        }
        if (name.endsWith("_slab") && !name.contains("stone")) {
            String planks = ns + name.substring(0, name.length() - "_slab".length()) + "_planks";
            return new Recipe(new String[] {"PPP"}, Map.of('P', planks), 6);
        }
        return null;
    }

    /** Does this stack fit an ingredient ("planks", "log", "log:minecraft:oak", "cobble", "coal", "slab" or an exact id)? */
    static Predicate<ItemStack> ingredient(String what) {
        return stack -> {
            if (stack.isEmpty()) {
                return false;
            }
            String id = Game.itemId(stack);
            return switch (what) {
                case "planks" -> stack.is(ItemTags.PLANKS);
                case "log" -> stack.is(ItemTags.LOGS);
                case "cobble" -> id.equals("minecraft:cobblestone") || id.equals("minecraft:cobbled_deepslate") || id.equals("minecraft:blackstone");
                case "coal" -> id.equals("minecraft:coal") || id.equals("minecraft:charcoal");
                case "slab" -> stack.is(ItemTags.WOODEN_SLABS);
                default -> {
                    if (what.startsWith("log:")) {
                        // oak → oak_log, stripped_oak_log, oak_wood; crimson → crimson_stem.
                        String wood = what.substring(4);
                        String plain = wood.substring(wood.indexOf(':') + 1);
                        String ns = wood.substring(0, wood.indexOf(':') + 1);
                        yield stack.is(ItemTags.LOGS) && id.startsWith(ns) && (id.contains(":" + plain + "_") || id.contains(":stripped_" + plain + "_"));
                    }
                    yield id.equals(what);
                }
            };
        };
    }

    // -----------------------------------------------------------------------
    // Game steps (each on the client thread)

    private static <T> T onClient(Supplier<T> work) throws Exception {
        return Minecraft.getInstance().submit(work).get(5, TimeUnit.SECONDS);
    }

    private static void pause(long millis) throws InterruptedException {
        Thread.sleep(millis);
    }

    /** The player's own inventory slots (main and hotbar) in a menu: menu slot numbers. */
    private static List<Integer> playerSlots(Player player, AbstractContainerMenu menu) {
        List<Integer> slots = new ArrayList<>();
        for (int i = 0; i < menu.slots.size(); i++) {
            Slot slot = menu.slots.get(i);
            if (slot.container == player.getInventory() && slot.getContainerSlot() < 36) {
                slots.add(i);
            }
        }
        return slots;
    }

    private static int count(Player player, AbstractContainerMenu menu, Predicate<ItemStack> fits) {
        int sum = 0;
        for (int i : playerSlots(player, menu)) {
            ItemStack stack = menu.slots.get(i).getItem();
            if (fits.test(stack)) {
                sum += stack.getCount();
            }
        }
        return sum;
    }

    private static void click(AbstractContainerMenu menu, int slot, int button, ClickType type) {
        Minecraft mc = Minecraft.getInstance();
        mc.gameMode.handleInventoryMouseClick(menu.containerId, slot, button, type, mc.player);
    }

    /** Crafting grid slots (menu slot numbers) for a recipe placed at the grid's top left. */
    private static int[][] grid(boolean table) {
        return table ? new int[][] {{1, 2, 3}, {4, 5, 6}, {7, 8, 9}} : new int[][] {{1, 2}, {3, 4}};
    }

    /**
     * Puts one batch of a recipe into the grid; `null` if all fit, else the missing ingredient.
     * Each ingredient: pick up its stack, right-click one into every cell, put the rest back.
     */
    private static String place(Recipe recipe, boolean table) throws Exception {
        return onClient(() -> {
            Minecraft mc = Minecraft.getInstance();
            Player player = mc.player;
            AbstractContainerMenu menu = table ? player.containerMenu : player.inventoryMenu;
            int[][] cells = grid(table);
            for (Map.Entry<Character, String> entry : recipe.key().entrySet()) {
                List<Integer> targets = new ArrayList<>();
                for (int r = 0; r < recipe.rows().length; r++) {
                    String row = recipe.rows()[r];
                    for (int c = 0; c < row.length(); c++) {
                        if (row.charAt(c) == entry.getKey()) {
                            targets.add(cells[r][c]);
                        }
                    }
                }
                Predicate<ItemStack> fits = ingredient(entry.getValue());
                int placed = 0;
                for (int source : playerSlots(player, menu)) {
                    if (placed >= targets.size()) {
                        break;
                    }
                    ItemStack stack = menu.slots.get(source).getItem();
                    if (!fits.test(stack)) {
                        continue;
                    }
                    click(menu, source, 0, ClickType.PICKUP);
                    while (placed < targets.size() && !menu.getCarried().isEmpty()) {
                        click(menu, targets.get(placed), 1, ClickType.PICKUP);
                        placed++;
                    }
                    click(menu, source, 0, ClickType.PICKUP);
                }
                if (placed < targets.size()) {
                    return entry.getValue();
                }
            }
            return null;
        });
    }

    /** Everything left in the grid goes back into the inventory. */
    private static void clearGrid(boolean table) throws Exception {
        onClient(() -> {
            Minecraft mc = Minecraft.getInstance();
            AbstractContainerMenu menu = table ? mc.player.containerMenu : mc.player.inventoryMenu;
            for (int[] row : grid(table)) {
                for (int slot : row) {
                    if (!menu.slots.get(slot).getItem().isEmpty()) {
                        click(menu, slot, 0, ClickType.QUICK_MOVE);
                    }
                }
            }
            if (!menu.getCarried().isEmpty()) {
                // Nothing should be on the cursor; put it anywhere free rather than drop it.
                for (int slot : playerSlots(mc.player, menu)) {
                    if (menu.slots.get(slot).getItem().isEmpty()) {
                        click(menu, slot, 0, ClickType.PICKUP);
                        break;
                    }
                }
            }
            return null;
        });
    }

    /** Takes the result; returns its id and count, or null when the grid makes nothing. */
    private static String[] take(boolean table) throws Exception {
        pause(120);
        return onClient(() -> {
            Minecraft mc = Minecraft.getInstance();
            AbstractContainerMenu menu = table ? mc.player.containerMenu : mc.player.inventoryMenu;
            ItemStack result = menu.slots.get(0).getItem();
            if (result.isEmpty()) {
                return null;
            }
            String[] made = {Game.itemId(result), String.valueOf(result.getCount())};
            click(menu, 0, 0, ClickType.QUICK_MOVE);
            return made;
        });
    }

    // -----------------------------------------------------------------------
    // Crafting table

    private static BlockPos nearbyTable(int range) {
        Minecraft mc = Minecraft.getInstance();
        BlockPos feet = mc.player.blockPosition();
        BlockPos best = null;
        double bestDistance = Double.MAX_VALUE;
        for (int x = -range; x <= range; x++) {
            for (int y = -3; y <= 3; y++) {
                for (int z = -range; z <= range; z++) {
                    BlockPos pos = feet.offset(x, y, z);
                    String id = Game.blockId(mc.level.getBlockState(pos));
                    if (id.endsWith(":crafting_table")) {
                        double d = pos.distSqr(feet);
                        if (d < bestDistance) {
                            bestDistance = d;
                            best = pos;
                        }
                    }
                }
            }
        }
        return best;
    }

    /** Puts a crafting table from the inventory down next to the player (via the off hand). */
    private static boolean placeTable() throws Exception {
        boolean placed = onClient(() -> {
            Minecraft mc = Minecraft.getInstance();
            Player player = mc.player;
            AbstractContainerMenu menu = player.inventoryMenu;
            Integer source = null;
            for (int slot : playerSlots(player, menu)) {
                if (Game.itemId(menu.slots.get(slot).getItem()).endsWith(":crafting_table")) {
                    source = slot;
                    break;
                }
            }
            if (source == null) {
                return false;
            }
            // SWAP with button 40 trades the slot with the off hand.
            click(menu, source, 40, ClickType.SWAP);
            BlockPos feet = player.blockPosition();
            for (Direction side : new Direction[] {player.getDirection(), Direction.NORTH, Direction.SOUTH, Direction.EAST, Direction.WEST}) {
                BlockPos spot = feet.relative(side);
                BlockPos ground = spot.below();
                if (mc.level.getBlockState(spot).isAir() && !mc.level.getBlockState(ground).isAir()) {
                    mc.gameMode.useItemOn(mc.player, InteractionHand.OFF_HAND, new BlockHitResult(Vec3.atCenterOf(ground).add(0, 0.5, 0), Direction.UP, ground, false));
                    // Whatever was in the off hand goes back.
                    click(menu, source, 40, ClickType.SWAP);
                    return true;
                }
            }
            click(menu, source, 40, ClickType.SWAP);
            return false;
        });
        pause(250);
        return placed;
    }

    private static boolean openTable() throws Exception {
        BlockPos table = onClient(() -> nearbyTable(4));
        if (table == null) {
            if (!placeTable()) {
                return false;
            }
            table = onClient(() -> nearbyTable(4));
            if (table == null) {
                return false;
            }
        }
        BlockPos target = table;
        onClient(() -> {
            Minecraft mc = Minecraft.getInstance();
            mc.gameMode.useItemOn(mc.player, InteractionHand.MAIN_HAND, new BlockHitResult(Vec3.atCenterOf(target), Direction.UP, target, false));
            return null;
        });
        for (int i = 0; i < 30; i++) {
            pause(50);
            if (onClient(() -> Minecraft.getInstance().player.containerMenu instanceof CraftingMenu)) {
                return true;
            }
        }
        return false;
    }

    private static void closeTable() throws Exception {
        onClient(() -> {
            Minecraft mc = Minecraft.getInstance();
            if (mc.player.containerMenu instanceof CraftingMenu) {
                mc.player.closeContainer();
            }
            return null;
        });
    }

    // -----------------------------------------------------------------------
    // The job

    /** How many batches of a sub-ingredient NOVA may craft along the way (planks, sticks). */
    private static final int MAX_STEPS = 64;

    /** Crafts `count` of an item (rounded up to whole batches), making planks and sticks as needed. */
    static JsonObject craft(String item, int count) throws Exception {
        Recipe recipe = recipe(item);
        if (recipe == null) {
            return Server.error("NOVA doesn't know how to craft " + item + " yet. Known: " + supported());
        }
        Map<String, Integer> made = new LinkedHashMap<>();
        int batches = Math.max(1, (int) Math.ceil(count / (double) recipe.makes()));
        String error = craftBatches(recipe, batches, made, 0);
        JsonObject answer = error == null ? new JsonObject() : Server.error(error);
        if (error == null) {
            answer.addProperty("ok", true);
        }
        JsonObject list = new JsonObject();
        made.forEach(list::addProperty);
        answer.add("made", list);
        return answer;
    }

    private static String craftBatches(Recipe recipe, int batches, Map<String, Integer> made, int depth) throws Exception {
        boolean table = !recipe.small();
        if (table && !openTable()) {
            return "No crafting table within reach and none in the inventory to place. Craft one (crafting_table) or walk to one.";
        }
        try {
            for (int b = 0; b < batches; b++) {
                String missing = place(recipe, table);
                if (missing != null) {
                    clearGrid(table);
                    // Planks from logs, sticks from planks, then try this batch again.
                    Recipe sub = switch (missing) {
                        case "planks" -> recipe("planks");
                        case "minecraft:stick" -> recipe("stick");
                        default -> missing.endsWith("_planks") ? recipe(missing) : null;
                    };
                    if (sub == null || depth >= 2 || made.values().stream().mapToInt(Integer::intValue).sum() > MAX_STEPS * 4) {
                        return "Not enough " + missing.replace("minecraft:", "") + " for " + (batches - b) + " more.";
                    }
                    if (table) {
                        closeTable();
                    }
                    String subError = craftBatches(sub, 1, made, depth + 1);
                    if (subError != null) {
                        return "Not enough " + missing.replace("minecraft:", "") + ": " + subError;
                    }
                    if (table && !openTable()) {
                        return "The crafting table is out of reach now.";
                    }
                    b--;
                    continue;
                }
                String[] result = take(table);
                if (result == null) {
                    clearGrid(table);
                    return "The game made nothing from that recipe (unknown in this version, or a mod changed it).";
                }
                made.merge(result[0], Integer.parseInt(result[1]), Integer::sum);
            }
            return null;
        } finally {
            clearGrid(table);
            if (table) {
                closeTable();
            }
        }
    }
}
