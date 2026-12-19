# PadLite Local UDP Telemetry API (Tier 2)

PadLite `v1.1.0+` includes an optional local UDP listener (off by default) (`127.0.0.1`, default port `6969`) that allows game mods, sim-racing bridges, and custom scripts to dynamically control **L2/R2 Adaptive Triggers**, **Lightbar RGB**, and **Player LEDs** in real time without kernel drivers.

## Enabling the API
1. Open **PadLite → Settings**.
2. In the **Local UDP Telemetry API (Tier 2)** card, turn on **Listen for JSON packets on 127.0.0.1** and choose a port (`1024–65535`, default `6969`).
3. Ensure the active profile does **not** have **Native Passthrough** enabled (in Native Passthrough mode, PadLite suspends all HID overrides including UDP).

> **Security:** The listener binds strictly to loopback (`127.0.0.1`), ignores non-loopback packets, and rejects payloads larger than `4096` bytes.

---

## JSON Packet Format
Send a single UTF-8 JSON object per UDP datagram. Every field is optional; omitted fields keep their current value.

| Field | Type | Description |
|---|---|---|
| `left_trigger` | `TriggerEffect` object | Adaptive trigger effect for **L2** (`off`, `feedback`, `weapon`, `vibration`, `multi_feedback`, `multi_vibration`, `bow`, `galloping`, `machine`). |
| `right_trigger` | `TriggerEffect` object | Adaptive trigger effect for **R2** (same modes). |
| `lightbar` | `[u8, u8, u8]` | Lightbar RGB color (`[R, G, B]`, `0..255`). |
| `player_leds` | `u8` | Player LED pattern: `0` off, `1..4` player number, `5` all five LEDs. |
| `reset` | `bool` | If `true`, clears the UDP override and restores the active PadLite profile. |

### Supported `TriggerEffect` Objects
- Off: `{"mode": "off"}`
- Feedback / Rigid Wall: `{"mode": "feedback", "position": 1, "strength": 8}` (`position`: `0..9`, `strength`: `0..8`)
- Weapon Recoil: `{"mode": "weapon", "start": 2, "end": 6, "strength": 7}` (`start`: `2..7`, `end`: `start+1..8`, `strength`: `0..8`)
- Vibration: `{"mode": "vibration", "position": 1, "amplitude": 6, "frequency": 30}` (`frequency`: `0..255`)
- 10-Zone Multi-Feedback (e.g. progressive brake): `{"mode": "multi_feedback", "zones": [0, 1, 2, 3, 4, 5, 6, 7, 8, 8]}`
- 10-Zone Multi-Vibration: `{"mode": "multi_vibration", "zones": [0, 0, 2, 4, 6, 6, 6, 6, 6, 6], "frequency": 25}`
- Bow Tension: `{"mode": "bow", "start": 1, "end": 7, "strength": 7, "snap": 5}` (`start`: `0..7`, `end`: `start+1..8`, `strength` and `snap`: `0..8`)
- Galloping: `{"mode": "galloping", "start": 1, "end": 8, "first": 1, "second": 5, "frequency": 20}` (`start`: `0..8`, `end`: `start+1..9`, `first`: `0..6`, `second`: `first+1..7`)
- Machine: `{"mode": "machine", "start": 1, "end": 8, "amp_a": 4, "amp_b": 4, "frequency": 20, "period": 5}` (`start`: `0..8`, `end`: `start+1..9`, `amp_a` and `amp_b`: `0..7`)

---

## Example Payload
```json
{
  "left_trigger": { "mode": "multi_feedback", "zones": [0, 1, 2, 3, 4, 5, 6, 7, 8, 8] },
  "right_trigger": { "mode": "weapon", "start": 2, "end": 6, "strength": 7 },
  "lightbar": [255, 64, 0],
  "player_leds": 1
}
```

### Sending a Test Packet (PowerShell)
```powershell
$udp = New-Object System.Net.Sockets.UdpClient
$json = '{"right_trigger":{"mode":"weapon","start":2,"end":6,"strength":7},"lightbar":[255,64,0]}'
$bytes = [Text.Encoding]::UTF8.GetBytes($json)
$udp.Send($bytes, $bytes.Length, '127.0.0.1', 6969) | Out-Null
$udp.Close()
```

### Resetting Back to Profile Settings (PowerShell)
```powershell
$udp = New-Object System.Net.Sockets.UdpClient
$bytes = [Text.Encoding]::UTF8.GetBytes('{"reset":true}')
$udp.Send($bytes, $bytes.Length, '127.0.0.1', 6969) | Out-Null
$udp.Close()
```

### Sending a Test Packet (Python)
```python
import json, socket

payload = {
    "right_trigger": {"mode": "weapon", "start": 2, "end": 6, "strength": 7},
    "lightbar": [255, 64, 0],
}
sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
sock.sendto(json.dumps(payload).encode("utf-8"), ("127.0.0.1", 6969))
```
