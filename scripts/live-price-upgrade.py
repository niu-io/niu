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
if step == "baseline":
    name = "Price review " + secrets.token_hex(5)
    provider = dict(admin(payload={"name": name}), name=name)
    identity.write_text(json.dumps(provider))
else:
    provider = json.loads(identity.read_text())

match, = [row for row in admin() if row["id"] == provider["id"]]
if match["name"] != provider["name"]:
    raise ValueError("Provider identity changed")
print(step, "Provider identity verified")
path = "/" + provider["id"] + "/prices"
if step == "upgraded":
    if admin(path) is not None:
        raise ValueError("Unexpected price source after migration")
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
    evidence.write_text(json.dumps(admin(path)))
elif step == "recovered":
    if json.loads(evidence.read_text()) != admin(path):
        raise ValueError("Restored price source differs from the pre-backup API response")
    print("Restored all current rates, evidence, revisions and overrides")
