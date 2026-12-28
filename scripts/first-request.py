#!/usr/bin/env python3
"""Run one paid Chat request on a fresh, operator-controlled USD installation."""

import argparse
import getpass
import json
import os
import sys
import uuid
from urllib.error import HTTPError, URLError
from urllib.parse import urlsplit
from urllib.request import HTTPRedirectHandler, ProxyHandler, Request, build_opener


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None  # Never forward an installation token to a redirect target.


def intent(action):
    return str(uuid.uuid5(uuid.NAMESPACE_URL, "https://niu.io/quickstart/v1/" + action))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--origin", default="http://127.0.0.1:2555")
    parser.add_argument("--model", help="Authorize one potentially billable call to this exact public model")
    args = parser.parse_args()
    url = urlsplit(args.origin)
    if (url.scheme != "https" and not (
        url.scheme == "http" and url.hostname in {"127.0.0.1", "localhost", "::1"}
    )) or not url.hostname or url.username is not None or url.path not in ("", "/") or url.query or url.fragment:
        sys.exit("Use the installation's HTTPS origin or a loopback HTTP origin.")
    origin = args.origin.rstrip("/")
    client = build_opener(ProxyHandler({}), NoRedirect())

    def call(path, token=None, body=None, action=None, method=None):
        headers = {"Accept": "application/json", "x-niu-log-payloads": "false"}
        if token:
            headers["Authorization"] = "Bearer " + token
        if action:
            headers["Idempotency-Key"] = intent(action)
        if body is not None:
            headers["Content-Type"] = "application/json"
        req = Request(origin + path, data=None if body is None else json.dumps(body).encode(),
                      headers=headers, method=method)
        try:
            with client.open(req, timeout=90) as res:
                if res.status != 204:
                    return json.load(res)
        except HTTPError as error:
            sys.exit(f"{req.get_method()} {path.rsplit('/', 1)[-1] if method != 'DELETE' else 'key revocation'} returned HTTP {error.code}. "
                     "Check the installation, credentials and Activity before retrying.")
        except (URLError, TimeoutError, OSError, ValueError):
            sys.exit("No verified response. Check Activity before retrying with the same inputs.")

    def callable_chat(path, key=None):
        return {row["id"]: row for row in call(path, key)["data"]
                if row.get("callable") is True and (row.get("capabilities") or {}).get("chat_completions") is True}

    models = callable_chat("/catalog/v1/models")
    if args.model is None:
        print(json.dumps(list(models), indent=2))
        return
    if args.model not in models or args.model == "*":
        sys.exit("Choose one callable public Chat model from the list.")
    billing = call("/api/v1/public/currency")["data"]
    if billing.get("currency") != "USD" or billing.get("billing_mode") != "currency":
        sys.exit("This example requires a USD installation with currency billing.")
    admin = os.environ.get("NIU_INSTALLATION_TOKEN") or getpass.getpass("One installation token: ")
    if not admin or "," in admin:
        sys.exit("Supply one installation token.")
    customer = call("/api/v1/admin/customers", admin, {
        "name": "First request", "account_kind": "organization",
        "create_default_workspace": True, "trial_credit_nanos": "1000000000",
    }, "customer")["data"]
    if customer["currency"] != "USD" or not customer.get("workspace_id"):
        sys.exit("Check the new customer's workspace and currency before continuing.")
    path = f"/api/v1/workspaces/{customer['workspace_id']}/keys"
    issued = call(path, admin, {
        "name": "First request", "allowed_models": [args.model], "ttl_seconds": 600,
        "spending_limit": {"currency": "USD", "limit_nanos": "1000000000"},
        "max_concurrent_requests": 1,
    }, "key")
    key = issued.get("token")
    if not key:
        print("A key was already issued. No new inference was sent. Inspect Activity for the original outcome.")
        return
    try:
        if args.model not in callable_chat("/v1/models", key):
            sys.exit("The selected model is unavailable for this key.")
        reply = call("/v1/chat/completions", key, {
            "model": args.model, "max_tokens": 32,
            "messages": [{"role": "user", "content": "Write a short greeting."}],
        })
        print(json.dumps({"model": reply["model"], "answer": reply["choices"][0]["message"].get("content"),
                          "usage": reply.get("usage")}, indent=2))
    finally:
        call(path + "/" + issued["key"]["id"], admin, method="DELETE")


if __name__ == "__main__":
    main()
