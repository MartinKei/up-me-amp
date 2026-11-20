"""Read-only Amp External API check. Print endpoint results, never payloads."""

import json
import os
import re
import sys
import time
from datetime import datetime, timedelta, timezone
from urllib.error import HTTPError
from urllib.parse import urlencode
from urllib.request import HTTPRedirectHandler, Request, build_opener


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


def check(opener, headers, name, path, accept, validate):
    try:
        request = Request(
            "https://ampcode.com/api/v2" + path, headers={**headers, "Accept": accept}
        )
        with opener.open(request, timeout=10) as response:
            if response.status == 200 and response.headers.get_content_type() == accept:
                if validate(response):
                    print(f"{name}: verified")
                    return "verified"
            print(f"{name}: unexpected response")
    except HTTPError as error:
        status = error.code
        error.close()
        print(f"{name}: HTTP {status}")
        if status in (401, 403):
            return "denied"
    except (OSError, ValueError):
        print(f"{name}: request or response failed")
    return "inconclusive"


def stream_ready(response):
    deadline = time.monotonic() + 15
    data = []
    for line in response:
        if time.monotonic() >= deadline:
            return False
        line = line.rstrip(b"\r\n")
        if line.startswith(b"data:"):
            data.append(line[5:].lstrip(b" "))
        elif not line and data:
            event = json.loads(b"\n".join(data))
            if isinstance(event, dict) and event.get("type") == "ready":
                return True
            data.clear()
    return False


def main():
    token = os.environ.get("UMA_AMP_ACCESS_TOKEN", "")
    headers = {"Authorization": "Bearer " + token} if token else {}
    opener = build_opener(NoRedirect())
    updated_after = datetime.now(timezone.utc) - timedelta(hours=24)
    query = urlencode({"limit": 1, "orderBy": "updatedAt", "updatedAfter": updated_after.isoformat()})
    ids = []

    def thread_list(response):
        body = json.load(response)
        threads = body.get("threads") if isinstance(body, dict) else None
        if not isinstance(threads, list):
            return False
        if threads and isinstance(threads[0], dict):
            thread_id = threads[0].get("id")
            if isinstance(thread_id, str) and re.fullmatch(r"T-[a-fA-F0-9-]+", thread_id):
                ids.append(thread_id)
        return True

    listing = check(opener, headers, "list", "/workspace/threads?" + query, "application/json", thread_list)
    # Do not use a real thread ID to check the unauthenticated endpoint.
    thread_id = ids[0] if ids else "T-00000000-0000-0000-0000-000000000000"

    def metadata(response):
        body = json.load(response)
        return bool(ids) and isinstance(body, dict) and body.get("id") == thread_id

    meta = check(opener, headers, "metadata", f"/threads/{thread_id}/metadata", "application/json", metadata)
    sse = check(opener, headers, "sse", "/workspace/threads/events", "text/event-stream", stream_ready)
    results = (listing, meta, sse)
    if token and all(result == "verified" for result in results):
        return 0
    if "denied" in results and "inconclusive" not in results:
        return 77
    return 1


if __name__ == "__main__":
    sys.exit(main())
