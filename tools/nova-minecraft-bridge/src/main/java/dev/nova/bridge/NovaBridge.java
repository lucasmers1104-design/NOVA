package dev.nova.bridge;

import net.fabricmc.api.ClientModInitializer;

/**
 * NOVA Bridge: lets the NOVA desktop assistant on this PC see the game (where the player is,
 * where trees are, what is in the inventory) and drive Baritone, so "fäll alle Bäume hier"
 * becomes one Baritone job instead of NOVA guessing from screenshots.
 *
 * SECURITY: the bridge listens on 127.0.0.1 only, on a random port, and answers only requests
 * that carry a random key it writes to config/nova-bridge.json in this game folder (readable
 * by the user's own programs, i.e. NOVA). It sends nothing to any server: Baritone moves the
 * player like a person at the keyboard would. NOVA decides on which servers that is allowed.
 */
public final class NovaBridge implements ClientModInitializer {
    public static final String VERSION = "1.1.0";

    @Override
    public void onInitializeClient() {
        try {
            Server.start();
        } catch (Exception e) {
            System.err.println("[NOVA Bridge] Could not start: " + e);
        }
    }
}
