"""Check actual workspace discovery after live probes on a local gateway.

Set NIU_API_KEY and supply aliases from the same workspace. No generation is
dispatched. Run again after a successful retry with the affected alias moved
from --unavailable to --verified.
"""

import argparse
import http.client
import json
import os
from urllib.parse import quote


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, required=True)
    parser.add_argument("--verified", action="append", default=[])
    parser.add_argument("--unavailable", action="append", default=[])
    args = parser.parse_args()
    if not (args.verified or args.unavailable):
        parser.error("Supply at least one alias to check")
    if set(args.verified) & set(args.unavailable):
        parser.error("Each alias must have one expected state")

    def read(path, expected=200):
        connection = http.client.HTTPConnection("127.0.0.1", args.port, timeout=15)
        try:
            connection.request("GET", path, headers={
                "Authorization": "Bearer " + os.environ["NIU_API_KEY"]
            })
            response = connection.getresponse()
            if response.status != expected:
                raise SystemExit(f"{path} returned {response.status}, expected {expected}")
            return json.load(response)
        finally:
            connection.close()

    entries = {entry["id"]: entry for entry in read("/v1/models")["data"]}
    for alias in args.verified + args.unavailable:
        detail_path = "/v1/models/" + quote(alias, safe="")
        if alias in args.verified:
            detail = read(detail_path)
            if (entries.get(alias, {}).get("callable") is not True
                    or detail.get("id") != alias or detail.get("callable") is not True):
                raise SystemExit(f"Missing verified route {alias}")
        else:
            if alias in entries:
                raise SystemExit(f"Unverified route advertised: {alias}")
            read(detail_path, 404)
        print(alias, "verified" if alias in args.verified else "excluded")


if __name__ == "__main__":
    main()
