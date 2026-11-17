// node --test tools/nova-wake/nova-wake.test.mjs
import assert from "node:assert/strict";
import { createSocket } from "node:dgram";
import { test } from "node:test";
import { homeAddress, magicPacket, sendMagic } from "./nova-wake.mjs";

test("the magic packet is 6 × 0xFF and the MAC 16 times", () => {
  const packet = magicPacket("0A:1B:2C:3D:4E:5F");
  assert.equal(packet.length, 102);
  assert.ok(packet.subarray(0, 6).equals(Buffer.alloc(6, 0xff)));
  for (let i = 0; i < 16; i++) assert.equal(packet.subarray(6 + i * 6, 12 + i * 6).toString("hex"), "0a1b2c3d4e5f");
  assert.ok(magicPacket("0a-1b-2c-3d-4e-5f").equals(packet));
  assert.throws(() => magicPacket("nope"), /MAC/);
});

test("only addresses of the home network are used", () => {
  assert.ok(homeAddress("192.168.1.255"));
  assert.ok(homeAddress("10.0.0.255"));
  assert.ok(homeAddress("172.20.255.255"));
  assert.ok(homeAddress("255.255.255.255"));
  assert.ok(!homeAddress("8.8.8.8"));
  assert.ok(!homeAddress("172.32.0.1"));
  assert.ok(!homeAddress("example.com"));
});

test("the packet goes out three times", async () => {
  const receiver = createSocket("udp4");
  await new Promise((resolve) => receiver.bind(0, "127.0.0.1", resolve));
  const got = [];
  receiver.on("message", (message) => got.push(message));
  await sendMagic("0A:1B:2C:3D:4E:5F", ["127.0.0.1"], [receiver.address().port], { gap: 10 });
  await new Promise((resolve) => setTimeout(resolve, 100));
  receiver.close();
  assert.equal(got.length, 3);
  assert.ok(got.every((message) => message.equals(magicPacket("0A:1B:2C:3D:4E:5F"))));
});
