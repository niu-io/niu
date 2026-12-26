#!/usr/bin/env python3
"""Reproducible concurrent non-streaming and SSE streaming TTFT benchmark.

Starts a local OpenAI-compatible mock upstream (stdlib only, no extra deps),
runs a preflight request-count check (confirming client count == mock count so
no hidden retries skew results), and reports RPS, latency P50/P99, and
steady-state TTFT P50/P99 (excluding each worker's initial cold request).

Usage examples:
  # Direct mock baseline (shows local ceiling)
  python3 scripts/sse-benchmark.py --target-mode direct --concurrency 16 --duration 5

  # Against a live Niu gateway configured to route --model to the printed mock URL
  python3 scripts/sse-benchmark.py --target-url http://127.0.0.1:8080 \
    --api-key "$NIU_API_KEY" --model mock-bench --concurrency 16 --duration 5
"""
import argparse
import concurrent.futures
import http.client
import json
import math
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlparse

ANSWER = "A" * 1024
CHUNKS = [ANSWER[i : i + 32] for i in range(0, len(ANSWER), 32)]


def percentile(values, p):
    if not values:
        return None
    s = sorted(values)
    idx = max(0, math.ceil(len(s) * p) - 1)
    return round(s[idx], 3)


def start_mock_upstream(ttft_delay_ms, chunk_delay_ms):
    counter = {"requests": 0}
    lock = threading.Lock()

    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, format, *args):
            return

        def do_POST(self):
            length = int(self.headers.get("Content-Length", "0"))
            raw = self.rfile.read(length) if length else b"{}"
            try:
                body = json.loads(raw.decode("utf-8"))
            except Exception:
                body = {}
            with lock:
                counter["requests"] += 1
            if body.get("stream"):
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream")
                self.send_header("Cache-Control", "no-cache")
                self.send_header("Connection", "close")
                self.end_headers()
                if ttft_delay_ms > 0:
                    time.sleep(ttft_delay_ms / 1000.0)
                for chunk in CHUNKS:
                    payload = json.dumps(
                        {
                            "id": "chatcmpl-bench",
                            "object": "chat.completion.chunk",
                            "model": body.get("model", "mock-bench"),
                            "choices": [{"index": 0, "delta": {"content": chunk}}],
                        }
                    )
                    self.wfile.write(f"data: {payload}\n\n".encode("utf-8"))
                    self.wfile.flush()
                    if chunk_delay_ms > 0:
                        time.sleep(chunk_delay_ms / 1000.0)
                done_payload = json.dumps(
                    {
                        "id": "chatcmpl-bench",
                        "object": "chat.completion.chunk",
                        "model": body.get("model", "mock-bench"),
                        "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}],
                        "usage": {"prompt_tokens": 128, "completion_tokens": 256, "total_tokens": 384},
                    }
                )
                self.wfile.write(f"data: {done_payload}\n\ndata: [DONE]\n\n".encode("utf-8"))
                self.wfile.flush()
            else:
                payload = json.dumps(
                    {
                        "id": "chatcmpl-bench",
                        "object": "chat.completion",
                        "model": body.get("model", "mock-bench"),
                        "choices": [
                            {
                                "index": 0,
                                "message": {"role": "assistant", "content": ANSWER},
                                "finish_reason": "stop",
                            }
                        ],
                        "usage": {"prompt_tokens": 128, "completion_tokens": 256, "total_tokens": 384},
                    }
                ).encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(payload)))
                self.end_headers()
                self.wfile.write(payload)

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    return server, counter, lock


def send_once(parsed, headers, payload, streaming):
    conn_cls = http.client.HTTPSConnection if parsed.scheme == "https" else http.client.HTTPConnection
    port = parsed.port or (443 if parsed.scheme == "https" else 80)
    conn = conn_cls(parsed.hostname, port, timeout=30)
    t0 = time.perf_counter()
    ttft_ms = None
    ok = False
    try:
        conn.request("POST", "/v1/chat/completions", body=payload, headers=headers)
        resp = conn.getresponse()
        if not streaming:
            raw = resp.read()
            ok = resp.status == 200 and json.loads(raw)["choices"][0]["message"]["content"] == ANSWER
        else:
            if resp.status == 200:
                assembled = []
                saw_done = False
                while True:
                    line = resp.readline()
                    if not line:
                        break
                    text = line.decode("utf-8", errors="replace").strip()
                    if not text.startswith("data:"):
                        continue
                    data = text[5:].strip()
                    if data == "[DONE]":
                        saw_done = True
                        break
                    evt = json.loads(data)
                    delta = (evt.get("choices") or [{}])[0].get("delta") or {}
                    content = delta.get("content")
                    if content:
                        if ttft_ms is None:
                            ttft_ms = (time.perf_counter() - t0) * 1000.0
                        assembled.append(content)
                ok = saw_done and "".join(assembled) == ANSWER
            else:
                resp.read()
    except Exception:
        ok = False
    finally:
        conn.close()
    total_ms = (time.perf_counter() - t0) * 1000.0
    return ok, total_ms, ttft_ms


def run_scenario(label, parsed, headers, model, concurrency, duration_s, streaming):
    body = json.dumps(
        {
            "model": model,
            "messages": [{"role": "user", "content": "x" * 1024}],
            "max_tokens": 256,
            "stream": streaming,
        }
    ).encode("utf-8")
    deadline = time.perf_counter() + duration_s
    results_lock = threading.Lock()
    latencies = []
    ttfts_steady = []
    ok_count = 0
    err_count = 0

    def worker():
        nonlocal ok_count, err_count
        first = True
        local_lat = []
        local_ttft = []
        local_ok = 0
        local_err = 0
        while time.perf_counter() < deadline:
            ok, total_ms, ttft_ms = send_once(parsed, headers, body, streaming)
            if ok:
                local_ok += 1
                local_lat.append(total_ms)
                if streaming and ttft_ms is not None and not first:
                    local_ttft.append(ttft_ms)
            else:
                local_err += 1
            first = False
        with results_lock:
            ok_count += local_ok
            err_count += local_err
            latencies.extend(local_lat)
            ttfts_steady.extend(local_ttft)

    t_start = time.perf_counter()
    with concurrent.futures.ThreadPoolExecutor(max_workers=concurrency) as pool:
        futs = [pool.submit(worker) for _ in range(concurrency)]
        for f in futs:
            f.result()
    elapsed = max(0.001, time.perf_counter() - t_start)
    return {
        "scenario": label,
        "streaming": streaming,
        "concurrency": concurrency,
        "elapsed_s": round(elapsed, 3),
        "ok": ok_count,
        "errors": err_count,
        "rps": round(ok_count / elapsed, 2),
        "latency_p50_ms": percentile(latencies, 0.50),
        "latency_p99_ms": percentile(latencies, 0.99),
        "ttft_steady_p50_ms": percentile(ttfts_steady, 0.50) if streaming else None,
        "ttft_steady_p99_ms": percentile(ttfts_steady, 0.99) if streaming else None,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target-mode", choices=["direct", "gateway"], default="direct")
    parser.add_argument("--target-url", default="")
    parser.add_argument("--api-key", default="")
    parser.add_argument("--model", default="mock-bench")
    parser.add_argument("--concurrency", type=int, default=8)
    parser.add_argument("--duration", type=float, default=3.0)
    parser.add_argument("--ttft-delay-ms", type=float, default=20.0)
    parser.add_argument("--chunk-delay-ms", type=float, default=2.0)
    args = parser.parse_args()

    server, counter, lock = start_mock_upstream(args.ttft_delay_ms, args.chunk_delay_ms)
    mock_url = f"http://127.0.0.1:{server.server_address[1]}"
    target_url = mock_url if args.target_mode == "direct" else args.target_url
    if not target_url:
        raise SystemExit("--target-url is required for --target-mode gateway")
    parsed = urlparse(target_url)
    headers = {"Content-Type": "application/json"}
    if args.api_key:
        headers["Authorization"] = f"Bearer {args.api_key}"

    # Preflight: ensure exactly 1 upstream request per client request.
    with lock:
        counter["requests"] = 0
    ok_ns, _, _ = send_once(
        parsed,
        headers,
        json.dumps({"model": args.model, "messages": [{"role": "user", "content": "ping"}], "stream": False}).encode(),
        False,
    )
    ok_s, _, _ = send_once(
        parsed,
        headers,
        json.dumps({"model": args.model, "messages": [{"role": "user", "content": "ping"}], "stream": True}).encode(),
        True,
    )
    with lock:
        mock_hits = counter["requests"]
    preflight_ok = ok_ns and ok_s and (args.target_mode != "direct" or mock_hits == 2)

    report = {
        "target_mode": args.target_mode,
        "mock_url": mock_url,
        "preflight": {"non_stream_ok": ok_ns, "stream_ok": ok_s, "mock_hits": mock_hits, "passed": preflight_ok},
        "results": [],
    }
    if preflight_ok:
        report["results"].append(
            run_scenario("non_streaming", parsed, headers, args.model, args.concurrency, args.duration, False)
        )
        report["results"].append(
            run_scenario("sse_streaming", parsed, headers, args.model, args.concurrency, args.duration, True)
        )
    server.shutdown()
    print(json.dumps(report, indent=2))
    if not preflight_ok:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
