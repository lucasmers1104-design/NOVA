#!/usr/bin/env node
// NOVA's wake helper: runs on a device that is always on in the home network (Raspberry Pi, NAS,
// another PC) and wakes the gaming PC with Wake-on-LAN when the NOVA app on the phone asks for it.
// A switched-off PC can't hear the relay, and a phone outside the home WLAN can't send broadcasts
// into it; this helper asks the relay for wake jobs and sends the magic packet inside the network.
// No router port forwarding: it only makes outgoing HTTPS requests.
//
// Settings from the environment:
//   NOVA_RELAY        the relay, e.g. https://nova.example.com
//   NOVA_WAKE         <mailbox>:<token>, shown by NOVA when you set up the helper
//   NOVA_WAKE_PORTS   UDP ports for the magic packet, default "9,7"
//
// Zero dependencies, Node 18 or newer.

import { createSocket } from "node:dgram";
import { isIPv4 } from "node:net";
import { pathToFileURL } from "node:url";

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** The magic packet: 6 × 0xFF, then the MAC address 16 times. */
export function magicPacket(mac) {
  const hex = String(mac ?? "").replace(/[:-]/g, "");
  if (!/^[0-9a-fA-F]{12}$/.test(hex)) throw new Error(`"${mac}" isn't a MAC address.`);
  const address = Buffer.from(hex, "hex");
  return Buffer.concat([Buffer.alloc(6, 0xff), ...Array.from({ length: 16 }, () => address)]);
}

/**
 * Whether the helper may send to this address: only broadcasts and addresses of home networks
 * (10/8, 172.16/12, 192.168/16, 169.254/16, 255.255.255.255), so nobody can use it to send
 * packets out into the internet.
 */
export function homeAddress(address) {
  if (!isIPv4(address)) return false;
  const [a, b] = address.split(".").map(Number);
  return address === "255.255.255.255" || a === 10 || (a === 172 && b >= 16 && b <= 31) || (a === 192 && b === 168) || (a === 169 && b === 254);
}

/** Sends the magic packet to every address and port, `times` times `gap` ms apart. */
export async function sendMagic(mac, addresses, ports, { times = 3, gap = 100 } = {}) {
  const packet = magicPacket(mac);
  const socket = createSocket("udp4");
  await new Promise((resolve, reject) => {
    socket.once("error", reject);
    socket.bind(0, () => {
      socket.setBroadcast(true);
      resolve();
    });
  });
  try {
    for (let round = 0; round < times; round++) {
      if (round) await sleep(gap);
      for (const address of addresses) {
        for (const port of ports) await new Promise((resolve, reject) => socket.send(packet, port, address, (error) => (error ? reject(error) : resolve())));
      }
    }
  } finally {
    socket.close();
  }
}

async function main() {
  const relay = String(process.env.NOVA_RELAY ?? "").trim().replace(/\/+$/, "");
  const wake = String(process.env.NOVA_WAKE ?? "").trim();
  const ports = String(process.env.NOVA_WAKE_PORTS ?? "9,7")
    .split(",")
    .map((port) => Number(port.trim()))
    .filter((port) => Number.isInteger(port) && port > 0 && port < 65536);
  let host;
  try {
    const url = new URL(relay);
    if (url.protocol !== "https:" && url.hostname !== "localhost" && url.hostname !== "127.0.0.1") throw new Error();
    host = url.host;
  } catch {
    console.error("NOVA_RELAY fehlt oder ist keine https-Adresse (z. B. https://nova.example.com).");
    process.exit(1);
  }
  if (!/^[0-9a-f]{8}:[A-Za-z0-9_-]{43}$/.test(wake)) {
    console.error("NOVA_WAKE fehlt oder stimmt nicht. NOVA zeigt den Wert beim Einrichten des Weck-Helfers (<postfach>:<token>).");
    process.exit(1);
  }
  if (!ports.length) {
    console.error('NOVA_WAKE_PORTS enthält keinen gültigen Port (Standard: "9,7").');
    process.exit(1);
  }
  const mailbox = wake.split(":")[0];
  const headers = { authorization: `NovaWake ${wake}` };
  console.log(`nova-wake: warte auf Weck-Aufträge von ${host} (Postfach ${mailbox}, Ports ${ports.join(", ")})`);

  let backoff = 5_000;
  for (;;) {
    try {
      const response = await fetch(`${relay}/v1/remote/wake/inbox?wait=25`, { headers, signal: AbortSignal.timeout(40_000) });
      if (response.status === 401) throw new Error("der Relay kennt diesen Weck-Helfer nicht (mehr). Richte ihn in NOVA neu ein und trag den neuen NOVA_WAKE ein");
      if (!response.ok) throw new Error(`der Relay antwortet mit ${response.status}`);
      const { wake: jobs = [] } = await response.json();
      backoff = 5_000;
      for (const job of jobs) {
        const targets = (Array.isArray(job.broadcast) ? job.broadcast : []).filter(homeAddress);
        let ok = true;
        let error = null;
        try {
          if (!targets.length) throw new Error("keine Broadcast-Adresse im Heimnetz");
          await sendMagic(job.mac, targets, ports);
        } catch (failure) {
          ok = false;
          error = failure.message;
        }
        console.log(`${new Date().toISOString()} wecke ${job.mac} über ${targets.join(", ") || "-"}: ${ok ? "gesendet" : `fehlgeschlagen (${error})`}`);
        await fetch(`${relay}/v1/remote/wake/done`, {
          method: "POST",
          headers: { ...headers, "content-type": "application/json" },
          body: JSON.stringify({ id: job.id, ok, error }),
          signal: AbortSignal.timeout(15_000),
        }).catch((failure) => console.error(`nova-wake: konnte das Ergebnis nicht melden: ${failure.message}`));
      }
    } catch (error) {
      console.error(`nova-wake: ${error.message}; neuer Versuch in ${backoff / 1000} s`);
      await sleep(backoff);
      backoff = Math.min(backoff * 2, 60_000);
    }
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main();
