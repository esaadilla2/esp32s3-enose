import base64
import hashlib
import hmac
import json
import ssl
import time
import urllib.parse
from pathlib import Path

import paho.mqtt.client as mqtt


def load_env(path=".env"):
    values = {}

    for line in Path(path).read_text(encoding="utf-8-sig").splitlines():
        line = line.strip()

        if not line or line.startswith("#") or "=" not in line:
            continue

        key, value = line.split("=", 1)
        values[key.strip()] = value.strip().strip('"').strip("'")

    return values


# Baca konfigurasi lokal tanpa mencetak credential.
env = load_env()

host = env["AZURE_IOT_HOST"].strip()
device_id = env["AZURE_DEVICE_ID"].strip()
device_key = env["AZURE_DEVICE_KEY"].strip()

# Pastikan host hanya nama host IoT Hub.
host = (
    host.removeprefix("https://")
    .removeprefix("mqtts://")
    .rstrip("/")
)

# Buat SAS token untuk autentikasi perangkat.
expiry = int(time.time()) + 3600
resource_uri = f"{host}/devices/{device_id}".lower()
encoded_uri = urllib.parse.quote(resource_uri, safe="")

signature = base64.b64encode(
    hmac.new(
        base64.b64decode(device_key),
        f"{encoded_uri}\n{expiry}".encode("utf-8"),
        hashlib.sha256,
    ).digest()
).decode("utf-8")

sas_token = (
    f"SharedAccessSignature sr={encoded_uri}"
    f"&sig={urllib.parse.quote(signature, safe='')}"
    f"&se={expiry}"
)

topic = f"devices/{device_id}/messages/events/"

payload = json.dumps({
    "device_id": device_id,
    "firmware_version": "checkpoint-test-1.0.1",
})

connected = False
published = False
publish_failed = False


def on_connect(client, userdata, flags, reason_code, properties):
    global connected, publish_failed

    print(f"Kode koneksi MQTT: {reason_code}")

    if reason_code == 0:
        connected = True

        result, message_id = client.publish(
            topic,
            payload,
            qos=1,
        )

        print(
            "Publish diterima untuk diproses: "
            f"{result == mqtt.MQTT_ERR_SUCCESS}"
        )
        print(f"Message ID: {message_id}")

        if result != mqtt.MQTT_ERR_SUCCESS:
            publish_failed = True
            client.disconnect()
    else:
        publish_failed = True
        print("IoT Hub menolak koneksi.")


def on_publish(client, userdata, message_id, reason_code, properties):
    global published, publish_failed

    print(f"Konfirmasi publish, MID={message_id}, kode={reason_code}")

    if reason_code == 0:
        published = True
        print("Status publish: berhasil dikonfirmasi")
    else:
        publish_failed = True
        print("Status publish: broker melaporkan kegagalan")

    client.disconnect()


def on_disconnect(
    client,
    userdata,
    disconnect_flags,
    reason_code,
    properties,
):
    print(f"Kode putus koneksi MQTT: {reason_code}")


# Buat client terlebih dahulu, baru daftarkan callback.
client = mqtt.Client(
    mqtt.CallbackAPIVersion.VERSION2,
    client_id=device_id,
    protocol=mqtt.MQTTv311,
)

client.username_pw_set(
    f"{host}/{device_id}/?api-version=2021-04-12",
    sas_token,
)

client.tls_set(cert_reqs=ssl.CERT_REQUIRED)

client.on_connect = on_connect
client.on_publish = on_publish
client.on_disconnect = on_disconnect

try:
    print(f"Menghubungkan ke host: {host}")

    client.connect(host, 8883, keepalive=60)
    client.loop_start()

    deadline = time.time() + 25

    while time.time() < deadline and not published and not publish_failed:
        time.sleep(0.2)

    if not published and not publish_failed:
        print("Batas waktu konfirmasi tercapai.")

    client.disconnect()
    client.loop_stop()

    if not published:
        raise SystemExit(
            "Telemetry belum berhasil dikonfirmasi. "
            "Periksa log MQTT di atas."
        )

    print("Telemetry berhasil dikirim ke IoT Hub.")

except Exception as exc:
    print(f"Jenis error: {type(exc).__name__}")
    print(f"Detail error: {exc}")

    try:
        client.disconnect()
        client.loop_stop()
    except Exception:
        pass

    raise SystemExit(1)