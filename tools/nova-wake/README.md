# nova-wake

Der Weck-Helfer für die Fernsteuerung: Er läuft auf einem Gerät, das im Heimnetz immer an ist (Raspberry Pi, NAS, ein anderer PC), und weckt deinen Gaming-PC per Wake-on-LAN, wenn du in der NOVA-App auf dem Handy auf „PC einschalten“ tippst.

## Warum es ihn braucht

- Ein ausgeschalteter PC hört den Relay nicht. Er kann sich nicht selbst wecken.
- Ein Wake-on-LAN-Paket ist ein Broadcast im Heimnetz. Ein Handy unterwegs (Mobilfunk, fremdes WLAN) kann keinen Broadcast in dein Heimnetz schicken.
- Der Helfer fragt deshalb von innen beim Relay nach, ob ein Weckruf ansteht, und schickt das Paket selbst ins Heimnetz. Er baut nur ausgehende HTTPS-Verbindungen auf: **keine Portweiterleitung im Router nötig.**

Er braucht nur Node.js 18 oder neuer, keine weiteren Pakete. Er sendet nur an Adressen im Heimnetz (10.x, 172.16–31.x, 192.168.x, 169.254.x und 255.255.255.255).

## Einstellungen

| Variable | Bedeutung |
| --- | --- |
| `NOVA_RELAY` | Adresse deines Relays, z. B. `https://nova.deinedomain.de` |
| `NOVA_WAKE` | `<postfach>:<token>`, zeigt NOVA beim Einrichten des Weck-Helfers. Wie ein Passwort behandeln. |
| `NOVA_WAKE_PORTS` | UDP-Ports für das Weck-Paket, Standard `9,7` |

Der Helfer schreibt pro Weckruf eine Zeile ins Log, nie den Token.

## Auf einem Raspberry Pi einrichten

1. Node.js installieren (Raspberry Pi OS): `sudo apt install nodejs`, dann `node --version` prüfen (mindestens 18).
2. Das Skript ablegen:

   ```bash
   sudo mkdir -p /opt/nova-wake
   sudo cp nova-wake.mjs /opt/nova-wake/
   ```

3. Die Einstellungen in eine Datei, die nur root lesen darf:

   ```bash
   sudo tee /etc/nova-wake.env > /dev/null <<'EOF'
   NOVA_RELAY=https://nova.deinedomain.de
   NOVA_WAKE=0123abcd:dein-token-aus-nova
   EOF
   sudo chmod 600 /etc/nova-wake.env
   ```

4. Ein systemd-Dienst, damit er nach jedem Neustart wieder läuft (`/etc/systemd/system/nova-wake.service`):

   ```ini
   [Unit]
   Description=NOVA wake helper
   After=network-online.target
   Wants=network-online.target

   [Service]
   EnvironmentFile=/etc/nova-wake.env
   ExecStart=/usr/bin/node /opt/nova-wake/nova-wake.mjs
   Restart=always
   RestartSec=10
   DynamicUser=yes

   [Install]
   WantedBy=multi-user.target
   ```

5. Starten und prüfen:

   ```bash
   sudo systemctl daemon-reload
   sudo systemctl enable --now nova-wake
   journalctl -u nova-wake -f
   ```

   In NOVA auf dem Handy steht der Weck-Helfer danach als verbunden.

## Mit Docker (z. B. auf einem NAS)

Broadcasts kommen nur mit `--network host` im Heimnetz an; im normalen Docker-Netz bleiben sie im Container hängen.

```bash
docker run -d --name nova-wake --restart unless-stopped --network host \
  --env-file /pfad/zu/nova-wake.env \
  -v /pfad/zu/nova-wake.mjs:/app/nova-wake.mjs:ro \
  node:22-alpine node /app/nova-wake.mjs
```

## Am PC vorbereiten

Wake-on-LAN muss am PC an sein: im BIOS/UEFI („Wake on LAN“, „Power On By PCI-E“) und in Windows bei der Netzwerkkarte (Geräte-Manager → Netzwerkadapter → Eigenschaften → Energieverwaltung: „Gerät kann den Computer aus dem Ruhezustand aktivieren“ und „Nur Magic Packet“). Am zuverlässigsten klappt es per LAN-Kabel; über WLAN wecken die meisten PCs nicht.

## Fehler

- **„der Relay kennt diesen Weck-Helfer nicht (mehr)“:** In NOVA wurde der Helfer neu eingerichtet oder die Fernsteuerung abgeschaltet. Den neuen `NOVA_WAKE` eintragen und den Dienst neu starten.
- Bei Verbindungsproblemen versucht er es nach 5 Sekunden wieder, dann immer seltener bis höchstens einmal pro Minute.

## Test

```bash
node --test tools/nova-wake/nova-wake.test.mjs
```
