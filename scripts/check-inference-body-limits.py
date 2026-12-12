"""Probe a running local Niu gateway with a funded NIU_API_KEY. No model is selected."""

import argparse
import http.client
import os

ROUTES = (
    "/v1/chat/completions",
    "/v1/responses",
    "/v1/messages",
    "/v1/messages/count_tokens",
    "/v1/embeddings",
    "/v1/images/generations",
    "/v1beta/models/transport-check:generateContent",
)
LIMIT = 32 * 1024 * 1024


def probe(port, path, size, capture):
    # Valid JSON with no model or input reaches validation without dispatch.
    body = b"{}" + b" " * (size - 2)
    connection = http.client.HTTPConnection("127.0.0.1", port, timeout=45)
    try:
        headers = {
            "Authorization": "Bearer " + os.environ["NIU_API_KEY"],
            "Content-Type": "application/json",
            "x-niu-log-payloads": capture,
        }
        try:
            connection.request("POST", path, body, headers)
        except BrokenPipeError:
            # The server can reject Content-Length before reading all bytes.
            pass
        response = connection.getresponse()
        response.read()
        return response.status
    finally:
        connection.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", required=True, type=int)
    args = parser.parse_args()
    for path in ROUTES:
        for capture in ("true", "false"):
            statuses = [probe(args.port, path, size, capture) for size in (LIMIT, LIMIT + 1)]
            print(path, "capture", capture, "at limit and one byte over", statuses)
            if statuses != [400, 413]:
                raise SystemExit("Expected request validation followed by HTTP 413")


if __name__ == "__main__":
    main()
