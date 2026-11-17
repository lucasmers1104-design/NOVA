package dev.nova.bridge

import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress

/**
 * Wake-on-LAN for "PC starten" (NOVA Companion 1.3): the magic packet, 6 × 0xFF and then
 * the network card's address 16 times, as UDP broadcast on ports 9 and 7. Sending it says
 * nothing about whether the PC starts; only its answer does (the app waits for that).
 *
 * Blocks for about 200 ms: call it on a background thread, never on the main thread.
 */
object WakeOnLan {
  private val PORTS = intArrayOf(9, 7)
  private const val ROUNDS = 3
  private const val PAUSE_MS = 100L
  private const val EVERYONE = "255.255.255.255"
  private val IPV4 = Regex("^(\\d{1,3})\\.(\\d{1,3})\\.(\\d{1,3})\\.(\\d{1,3})$")

  /** "AA:BB:CC:DD:EE:FF" (or with dashes) as 6 bytes. */
  fun macBytes(mac: String): ByteArray {
    val parts = mac.trim().split(':', '-')
    if (parts.size != 6 || parts.any { it.length != 2 }) throw IllegalArgumentException("Keine gültige MAC-Adresse: $mac")
    val bytes = ByteArray(6)
    for (index in 0 until 6) {
      val value = parts[index].toIntOrNull(16) ?: throw IllegalArgumentException("Keine gültige MAC-Adresse: $mac")
      bytes[index] = value.toByte()
    }
    return bytes
  }

  fun packet(mac: ByteArray): ByteArray {
    val bytes = ByteArray(6 + 16 * mac.size)
    for (index in 0 until 6) bytes[index] = 0xFF.toByte()
    for (repeat in 0 until 16) System.arraycopy(mac, 0, bytes, 6 + repeat * mac.size, mac.size)
    return bytes
  }

  /** Only literal IPv4 addresses (no name lookups), each once, and always 255.255.255.255. */
  fun targets(addresses: List<String>): List<InetAddress> {
    val unique = LinkedHashSet<String>()
    for (address in addresses) {
      val trimmed = address.trim()
      val match = IPV4.matchEntire(trimmed) ?: continue
      if (match.groupValues.drop(1).all { it.toInt() <= 255 }) unique.add(trimmed)
    }
    unique.add(EVERYONE)
    // A literal address is parsed, not looked up.
    return unique.map { InetAddress.getByName(it) }
  }

  /** Sends three rounds, 100 ms apart. Returns the number of datagrams that went out; throws if none did. */
  fun send(mac: String, addresses: List<String>): Int {
    val payload = packet(macBytes(mac))
    val targets = targets(addresses)
    var sent = 0
    var lastError: Exception? = null
    DatagramSocket().use { socket ->
      socket.broadcast = true
      for (round in 0 until ROUNDS) {
        if (round > 0) Thread.sleep(PAUSE_MS)
        for (target in targets) {
          for (port in PORTS) {
            try {
              socket.send(DatagramPacket(payload, payload.size, target, port))
              sent += 1
            } catch (error: Exception) {
              // One address out of reach (e.g. no Wi-Fi) mustn't stop the others.
              lastError = error
            }
          }
        }
      }
    }
    if (sent == 0) {
      val reason = lastError?.message ?: "unbekannter Fehler"
      throw IllegalStateException("Das Weck-Signal ließ sich nicht senden ($reason). Ist dein Handy im WLAN?", lastError)
    }
    return sent
  }
}
