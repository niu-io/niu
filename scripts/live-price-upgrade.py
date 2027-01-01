"""Verify the isolated Compose upgrade against a current Provider document."""
import json
import os
from pathlib import Path
import runpy
import secrets
import sys
import time

api = runpy.run_path("scripts/live-provider-prices.py")
admin = api["admin"]
step = sys.argv[1]
root = Path(os.environ["CHECK_DIR"])
identity = root / "provider.json"
evidence = root / "source.json"


def create_provider():
    name = "Price review " + secrets.token_hex(5)
    return dict(admin(payload={"name": name}), name=name)


def source_path(provider):
    return "/" + provider["id"] + "/prices"


def populate(path):
    if admin(path) is not None:
        raise ValueError("Unexpected price source before synchronization")
    admin(path, dict(url="https://api-docs.deepseek.com/quick_start/pricing.md",
                     kind="doc", bps=8000, sync=True, daily=False, revision=0))
    for _ in range(60):
        time.sleep(1)
        row = admin(path)
        if row["status"] not in ("queued", "running"):
            break
    if not row["quotes"] or row["status"] not in ("ready", "partial"):
        raise ValueError(row.get("issue") or row["status"])
    api["check_adjustment"](path, row)
    return admin(path)


if step == "baseline":
    provider = create_provider()
    if "--existing-prices" in sys.argv[2:]:
        original = create_provider()
        provider["existing"] = {
            "id": original["id"],
            "source": populate(source_path(original)),
        }
    identity.write_text(json.dumps(provider))
else:
    provider = json.loads(identity.read_text())

match, = [row for row in admin() if row["id"] == provider["id"]]
if match["name"] != provider["name"]:
    raise ValueError("Provider identity changed")
print(step, "Provider identity verified")

existing = provider.get("existing")
if existing:
    if admin(source_path(existing)) != existing["source"]:
        raise ValueError("Pre-upgrade prices, evidence or adjustments changed")
    print(step, "Pre-upgrade rates, evidence, revisions and overrides verified")

path = source_path(provider)
if step == "upgraded":
    evidence.write_text(json.dumps(populate(path)))
elif step == "rollback" and existing and admin(path) is not None:
    raise ValueError("Post-upgrade prices leaked into the restored baseline")
elif step == "recovered":
    if json.loads(evidence.read_text()) != admin(path):
        raise ValueError("Restored price source differs from the pre-backup API response")
    print("Restored all current rates, evidence, revisions and overrides")
