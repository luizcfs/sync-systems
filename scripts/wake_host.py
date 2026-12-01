#!/usr/bin/env python3
"""
Standalone Wake-on-LAN utility for SyncSystems — zero external dependencies.

Automatically reads the first configured peer with a MAC address from
~/.syncsystems/peers.json (outside the repository), or accepts CLI arguments.

Usage:
  python3 scripts/wake_host.py
  python3 scripts/wake_host.py AA:BB:CC:DD:EE:FF 192.168.1.255
"""
import json
import os
import pathlib
import socket
import sys


def load_saved_wol_target() -> tuple[str | None, list[str]]:
    env_mac = os.environ.get("SYNCSYSTEMS_WOL_MAC")
    if env_mac:
        return env_mac, ["255.255.255.255"]

    peers_file = pathlib.Path.home() / ".syncsystems" / "peers.json"
    if peers_file.exists():
        try:
            peers = json.loads(peers_file.read_text(encoding="utf-8"))
            for peer in peers:
                mac = peer.get("mac_address")
                ip = peer.get("ip")
                if mac:
                    targets = ["255.255.255.255"]
                    if ip and ip.count(".") == 3:
                        parts = ip.split(".")
                        targets.append(f"{parts[0]}.{parts[1]}.{parts[2]}.255")
                        targets.append(ip)
                    return mac, targets
        except Exception:
            pass

    return None, ["255.255.255.255"]


def build_magic_packet(mac: str) -> bytes:
    clean = mac.replace(":", "").replace("-", "").strip()
    if len(clean) != 12:
        raise ValueError(f"Invalid MAC address: {mac}")
    mac_bytes = bytes.fromhex(clean)
    return b"\xff" * 6 + mac_bytes * 16


def send_wol(mac: str, targets: list[str]) -> None:
    packet = build_magic_packet(mac)
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sock:
        sock.setsockopt(socket.SOL_SOCKET, socket.SO_BROADCAST, 1)
        for addr in targets:
            for port in (9, 7):
                try:
                    sock.sendto(packet, (addr, port))
                except OSError:
                    pass
    print(f"⚡ Magic Packet sent via {', '.join(targets)} (UDP ports 9 & 7)")


if __name__ == "__main__":
    if len(sys.argv) > 1:
        mac_arg = sys.argv[1]
        target_args = [sys.argv[2]] if len(sys.argv) > 2 else ["255.255.255.255"]
    else:
        mac_arg, target_args = load_saved_wol_target()
        if not mac_arg:
            print(
                "No Wake-on-LAN MAC configured in ~/.syncsystems/peers.json.\n"
                "Pass one explicitly: python3 scripts/wake_host.py AA:BB:CC:DD:EE:FF",
                file=sys.stderr,
            )
            sys.exit(1)

    send_wol(mac_arg, target_args)
