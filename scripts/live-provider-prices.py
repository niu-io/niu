"""Check current anonymous API prices through a disposable local gateway."""
import json
import os
import secrets
import time
import urllib.error
import urllib.request
from decimal import Decimal

base = "http://127.0.0.1:5688/api/v1/admin/providers"
feed = "https://openrouter.ai/api/v1/models"


def admin(path="", payload=None):
    req = urllib.request.Request(
        base + path,
        json.dumps(payload).encode() if payload else None,
        headers={"Authorization": "Bearer " + os.environ["NIU_ADMIN_TOKENS"],
                 "Content-Type": "application/json"},
    )
    with urllib.request.urlopen(req, timeout=15) as res:
        return json.load(res)["data"]


def synchronize(url, kind="api", *, verify_adjustment=False):
    provider = admin(payload={"name": "Price review " + secrets.token_hex(5)})
    path = "/" + provider["id"] + "/prices"
    admin(path, dict(url=url, kind=kind, bps=8000, daily=False, sync=True, revision=0))
    for _ in range(60):
        time.sleep(2)
        row = admin(path)
        if row["status"] not in ("queued", "running"):
            break
    if verify_adjustment and row["status"] in ("ready", "partial"):
        check_adjustment(path, row)
    return row


def check_adjustment(path, row):
    model, snapshot = next((m, q) for m, q in row["quotes"].items()
                           if any(Decimal(r["amount"]) > 0 for r in q["quote"]["rates"]))
    rates = snapshot["quote"]["rates"]
    selected = next(i for i, rate in enumerate(rates) if Decimal(rate["amount"]) > 0)
    amounts = [None] * len(rates)
    amounts[selected] = rates[selected]["amount"]
    change = dict(model=model, revision=row["revision"], digest=snapshot["digest"],
                  bps=7500, amounts=amounts)
    admin(path, change)
    saved = admin(path)
    rule = saved["adjustments"][model]
    fixed, = rule["fixed"]
    if (saved["bps"] != 8000 or rule["bps"] != 7500 or
            any(fixed[k] != rates[selected][k] for k in ("tier", "meter", "unit", "condition", "amount")) or
            saved["quotes"] != row["quotes"]):
        raise ValueError("Stored override does not match its referenced rate")
    for stale in (change, dict(change, revision=saved["revision"], digest="0" * 64)):
        try:
            admin(path, stale)
        except urllib.error.HTTPError as err:
            if err.code != 409:
                raise
        else:
            raise ValueError("A stale adjustment was accepted")
    if admin(path) != saved:
        raise ValueError("A rejected adjustment changed the source")
    print("Verified Provider discount, model override, revision and digest guards.")


def check():
    row = synchronize(feed, verify_adjustment=True)
    if row["status"] not in ("ready", "partial"):
        raise RuntimeError(row.get("issue") or row["status"])
    with urllib.request.urlopen(feed, timeout=20) as res:
        listed = {m["id"]: m["pricing"] for m in json.load(res)["data"]}
    count = 0
    keys = {"input": "prompt", "text_output": "completion", "cache": "input_cache_read",
            "requests": "request", "cache_write_tokens": "input_cache_write"}
    for model, item in row["quotes"].items():
        for rate in item["quote"]["rates"]:
            key = keys[rate["meter"]]
            if rate["condition"] == "1h":
                key += "_1h"
            scale = 1 if key == "request" else 1000000
            if (item["currency"] != "USD" or rate["unit"] != ("request" if scale == 1 else "1M tokens")
                    or Decimal(rate["amount"]) != Decimal(listed[model][key]) * scale):
                raise ValueError(f"Check {model} {key} against the current feed")
            count += 1
    if count == 0:
        raise ValueError("No comparable prices")
    print(f"Verified {count} published rates across {len(row['quotes'])} models against a second live read.")


if __name__ == "__main__":
    url = "https://typesafe.ai/pricing"
    result = synchronize(url, "doc")
    if result["status"] not in ("ready", "partial") or not result["quotes"]:
        raise ValueError(f"TypeSafe source unavailable ({result['issue']})")
    with urllib.request.urlopen(urllib.request.Request(url, headers={"Accept": "text/markdown"}), timeout=20) as res:
        page = res.read().decode().lower()
    for model, item in result["quotes"].items():
        if model.lower() not in page or not item["quote"]["rates"]:
            raise ValueError("Check TypeSafe source model")
        for rate in item["quote"]["rates"]:
            if rate["amount"] != "0" and rate["amount"] not in page:
                raise ValueError("Check TypeSafe source amount")
    print(f"Verified {len(result['quotes'])} TypeSafe models against the current Markdown document.")
    check()
    for url in ("https://fastrouter.wecitytech.com/api/pricing", "https://api.babelark.ai/api/pricing"):
        result = synchronize(url)
        if result["issue"] != "ratios" or result["quotes"] or result["status"] != "failed":
            raise ValueError(f"Check current ratio feed {url} ({result['issue']})")
        print(f"Verified {url} has no inferred monetary quotes for relative prices.")
