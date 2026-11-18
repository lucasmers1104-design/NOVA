package dev.nova.bridge;

import net.minecraft.client.Minecraft;
import net.minecraft.network.chat.Component;

/**
 * NOVA in the game (1.13.1): what NOVA is doing goes into the action bar above the hotbar,
 * questions and answers into the chat (only on this PC, never sent to the server), so the
 * player sees NOVA without leaving the game. Client thread only.
 */
final class Hud {
    /** The player's own "pause on lost focus", while a job of NOVA's switches it off. */
    private static Boolean savedPause;

    private Hud() {}

    static void show(String text, boolean chat) {
        Minecraft mc = Minecraft.getInstance();
        if (text == null || text.isBlank() || mc.player == null) {
            return;
        }
        String clipped = text.length() > 300 ? text.substring(0, 297) + "…" : text;
        if (chat) {
            mc.gui.getChat().addMessage(Component.literal("§d[NOVA]§r " + clipped));
        } else {
            mc.gui.setOverlayMessage(Component.literal("§d● NOVA§r " + clipped), false);
        }
    }

    /**
     * While NOVA works, Minecraft keeps running when the player looks at another window
     * (it would open the pause menu and stop Baritone otherwise).
     */
    static void keepRunning(boolean on) {
        var options = Minecraft.getInstance().options;
        if (on) {
            if (savedPause == null) {
                savedPause = options.pauseOnLostFocus;
            }
            options.pauseOnLostFocus = false;
        } else if (savedPause != null) {
            options.pauseOnLostFocus = savedPause;
            savedPause = null;
        }
    }
}
