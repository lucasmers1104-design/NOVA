package dev.nova.bridge;

import baritone.api.BaritoneAPI;
import baritone.api.IBaritone;
import com.google.gson.JsonObject;

/**
 * Everything that touches Baritone, in one class: it is only loaded when Baritone is installed
 * (Commands checks first), so the bridge also runs without it. Client thread only.
 */
final class BaritoneLink {
    /** The user's own exploreForBlocks setting, while a job of NOVA's changes it. */
    private static Boolean savedExplore;

    private BaritoneLink() {}

    private static IBaritone primary() {
        return BaritoneAPI.getProvider().getPrimaryBaritone();
    }

    static void describe(JsonObject into) {
        IBaritone baritone = primary();
        var process = baritone.getPathingControlManager().mostRecentInControl();
        boolean active = process.isPresent() && process.get().isActive();
        into.addProperty("active", active || baritone.getPathingBehavior().isPathing());
        into.addProperty("process", process.map(p -> p.displayName()).orElse(null));
        var goal = baritone.getPathingBehavior().getGoal();
        into.addProperty("goal", goal == null ? null : goal.toString());
        baritone.getPathingBehavior().estimatedTicksToGoal().ifPresent(ticks -> into.addProperty("etaSeconds", Math.round(ticks / 20.0)));
    }

    /**
     * Mines `count` of these blocks, nearest first, and picks up what drops. For felling trees
     * (`stayClose`) Baritone doesn't go exploring for more once the known ones are done.
     */
    static void mine(int count, String[] ids, boolean stayClose) {
        var settings = BaritoneAPI.getSettings();
        if (stayClose) {
            if (savedExplore == null) {
                savedExplore = settings.exploreForBlocks.value;
            }
            settings.exploreForBlocks.value = false;
        }
        settings.allowBreak.value = true;
        settings.mineScanDroppedItems.value = true;
        primary().getMineProcess().mineByName(count, ids);
    }

    static boolean execute(String command) {
        return primary().getCommandManager().execute(command);
    }

    static void stop() {
        IBaritone baritone = primary();
        baritone.getMineProcess().cancel();
        baritone.getPathingBehavior().cancelEverything();
        restoreSettings();
    }

    static void restoreSettings() {
        if (savedExplore != null) {
            BaritoneAPI.getSettings().exploreForBlocks.value = savedExplore;
            savedExplore = null;
        }
    }
}
