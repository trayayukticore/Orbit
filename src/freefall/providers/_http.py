"""Small shared HTTP helpers for adapters (httpx only, no vendor SDKs)."""

from __future__ import annotations

import asyncio
import json
import socket
import ssl
from typing import Any, AsyncIterator

import httpx

from ..config import _is_loopback, ensure_loopback_no_proxy
from ..redact import redact
from .base import ProviderError, StreamTiming

DEFAULT_TIMEOUT = httpx.Timeout(connect=8.0, read=60.0, write=30.0, pool=5.0)
USER_AGENT = "freefall/0.1"

# base URL -> (event loop, pooled client). An httpx.AsyncClient belongs to
# the loop that first used it (its pool holds loop-owned sockets and locks),
# so a client from a finished loop must never be handed to the next one: the
# CLI runs several asyncio.run() blocks in one process.
_clients: dict[str, tuple[asyncio.AbstractEventLoop, httpx.AsyncClient]] = {}


def _origin(url: str) -> str:
    """Keep local and remote pools separate without caching paths or query strings."""
    target = httpx.URL(url)
    return f"{target.scheme}://{target.netloc.decode('ascii')}"


def client(base_url: str = "") -> httpx.AsyncClient:
    """One pooled client per base URL and event loop so TLS sessions are reused."""
    ensure_loopback_no_proxy()
    loop = asyncio.get_running_loop()
    entry = _clients.get(base_url)
    if entry is None or entry[0] is not loop or entry[1].is_closed:
        # Match doctor: a local model should not require NO_PROXY to be reachable.
        c = httpx.AsyncClient(
            timeout=DEFAULT_TIMEOUT,
            headers={"user-agent": USER_AGENT},
            trust_env=not _is_loopback(httpx.URL(base_url).host),
        )
        _clients[base_url] = (loop, c)
    else:
        c = entry[1]
    return c


async def aclose_all() -> None:
    """Close this loop's pooled clients. Clients from another loop cannot be
    closed safely from here; they are dropped and reclaimed by the GC."""
    loop = asyncio.get_running_loop()
    for key in [k for k, (owner, _) in _clients.items() if owner is loop]:
        await _clients.pop(key)[1].aclose()


def _safe_error_text(body: bytes, limit: int = 400) -> str:
    """Error message only, with credentials scrubbed. Drops account ids and
    other echoed fields; keeps the error code when the body has one."""
    text = body.decode("utf-8", "replace")
    try:
        data = json.loads(text)
        err = data.get("error", data) if isinstance(data, dict) else data
        if isinstance(err, list) and err and isinstance(err[0], dict):
            err = err[0].get("error", err[0])
        if isinstance(err, dict):
            text = str(err.get("message") or err.get("type") or err.get("status") or err)
            code = err.get("code") or err.get("status")
            if isinstance(code, (str, int)) and str(code) not in text:
                text = f"{code}: {text}"
        else:
            text = str(err)
    except (ValueError, AttributeError):
        pass
    # Scrub before cutting, so a key is never left half-visible at the limit.
    return redact(text)[:limit]


async def _sse_data(resp: httpx.Response) -> AsyncIterator[str | None]:
    """Mark event boundaries with None, including a missing final blank line."""
    async for line in resp.aiter_lines():
        if not line:
            yield None
        elif line.startswith("data:"):
            data = line[5:].strip()
            if data == "[DONE]":
                break
            if data:
                yield data
    yield None


def _status_code_name(status: int) -> str:
    if status in (401, 403):
        return "bad_key"
    if status == 402:
        return "no_credits"
    if status == 404:
        return "model_not_found"
    if status == 429:
        return "rate_limited"
    if status >= 500:
        return "provider_down"
    return "http_error"


def _plain_http_error(status: int, host: str, body: bytes, retry_after: float | None = None) -> str:
    """User-readable provider errors for the statuses a first-run / free-tier
    user actually hits; the scrubbed detail is kept in brackets."""
    detail = _safe_error_text(body)
    if status in (401, 403):
        return (
            f"{host} rejected the API key (HTTP {status}). The key is wrong, revoked, or for another "
            f"provider: paste it again in Settings > Models. ({detail})"
        )
    if status == 402:
        return (
            f"{host}: no credits for this model (HTTP 402). Pick a :free model "
            f"in Settings > Models or add credits. ({detail})"
        )
    if status == 404:
        return (
            f"{host}: model not found (HTTP 404). The model name may be mistyped or retired: "
            f"pick the model again in Settings > Models. ({detail})"
        )
    if status == 429:
        wait = f" Try again in about {retry_after:.0f} s." if retry_after else " Wait a few seconds and ask again."
        return f"{host}: rate limited (HTTP 429) — free models are throttled when busy.{wait} ({detail})"
    if status >= 500:
        return f"{host} is having trouble (HTTP {status}). Wait a minute and ask again. ({detail})"
    return f"HTTP {status} from {host}: {detail}"


def http_error(status: int, host: str, body: bytes, retry_after: float | None = None) -> ProviderError:
    return ProviderError(
        _plain_http_error(status, host, body, retry_after), code=_status_code_name(status), status=status
    )


def _chain(exc: BaseException):
    seen = set()
    while exc is not None and id(exc) not in seen:
        seen.add(id(exc))
        yield exc
        exc = exc.__cause__ or exc.__context__


def plain_transport_error(exc: Exception, url: str) -> ProviderError:
    """A connection failure in plain words, classified for the connection
    test. Raw httpx text ("[Errno -2] Name or service not known") reads as
    "not connecting to internet" whatever the real cause is, so name it:
    no internet/DNS, a dead proxy, TLS, a local server that is not running,
    or a provider that took too long. Never echoes a proxy URL (credentials)."""
    target = httpx.URL(url)
    host = target.host or "the provider"
    where = f"{host}:{target.port}" if target.port else host
    chain = list(_chain(exc))
    text = " ".join(str(e) for e in chain).lower()
    if any(isinstance(e, httpx.ProxyError) for e in chain):
        return ProviderError(
            f"Could not reach {host} through the proxy set in HTTPS_PROXY. Check the proxy address, "
            "or clear HTTPS_PROXY if you do not use a proxy, then try again.",
            code="proxy",
        )
    if any(isinstance(e, ssl.SSLError) for e in chain) or "certificate" in text:
        return ProviderError(
            f"The secure connection to {host} failed (TLS/certificate). Check the computer's date and "
            "time, and any antivirus or proxy that inspects HTTPS, then try again.",
            code="tls",
        )
    if isinstance(exc, httpx.TimeoutException):
        if isinstance(exc, httpx.ConnectTimeout):
            return ProviderError(
                f"Connecting to {host} timed out. Check the internet connection (and any VPN or proxy), "
                "then try again.",
                code="no_internet",
            )
        return ProviderError(
            f"{host} took too long to reply. It may be busy: wait a few seconds and ask again.",
            code="timeout",
        )
    if (
        any(isinstance(e, socket.gaierror) for e in chain)
        or "getaddrinfo" in text
        or "name or service" in text
        or "nodename nor servname" in text
        or "temporary failure in name resolution" in text
    ):
        return ProviderError(
            f"Cannot reach {host}: its name does not resolve, which usually means no internet "
            "connection or a DNS problem. Check the connection and try again.",
            code="no_internet",
        )
    if _is_loopback(host):
        return ProviderError(
            f"Nothing is answering at {where}. Is the local model server running? "
            "Start it, or pick a cloud model in Settings > Models.",
            code="local_unreachable",
        )
    if any(isinstance(e, ConnectionRefusedError) for e in chain):
        return ProviderError(
            f"{host} refused the connection. A firewall, VPN or proxy may be blocking it; check those, then try again.",
            code="no_internet",
        )
    return ProviderError(
        f"Cannot reach {host} ({type(exc).__name__}). Check the internet connection and try again.",
        code="no_internet",
    )


async def sse_json(
    url: str,
    *,
    headers: dict[str, str],
    payload: dict[str, Any],
    timing: StreamTiming | None = None,
    base_url: str = "",
) -> AsyncIterator[dict[str, Any]]:
    """POST `payload` and yield each SSE `data:` JSON object as it arrives.

    One automatic retry on HTTP 429 before anything is yielded (free-tier
    throttling is transient), honouring Retry-After up to 5 s. A longer
    Retry-After is reported at once instead of sleeping through it: a silent
    20 s wait reads as "not connecting"."""
    c = client(base_url or _origin(url))
    for attempt in (0, 1):
        try:
            async with c.stream("POST", url, headers=headers, json=payload) as resp:
                if timing:
                    timing.mark_headers()
                if resp.status_code == 429 and attempt == 0:
                    body = await resp.aread()
                    try:
                        wait = float(resp.headers.get("retry-after") or 2)
                    except ValueError:
                        wait = 2.0
                    if wait > 5.0:
                        raise http_error(429, httpx.URL(url).host, body, retry_after=wait)
                    await asyncio.sleep(max(wait, 0.5))
                    continue
                if resp.status_code >= 400:
                    body = await resp.aread()
                    raise http_error(resp.status_code, httpx.URL(url).host, body)
                async for event in _sse_events(resp):
                    yield event
                return
        except httpx.TransportError as exc:
            raise plain_transport_error(exc, url) from exc


async def _sse_events(resp: httpx.Response) -> AsyncIterator[dict[str, Any]]:
    pending: list[str] = []
    async for data in _sse_data(resp):
        if data is None:
            if not pending:
                continue
            raw = "\n".join(pending)
            pending.clear()
        elif pending:
            pending.append(data)
            continue
        else:
            # Some compatible servers omit separators between complete objects.
            raw = data
        try:
            event = json.loads(raw)
        except json.JSONDecodeError as exc:
            # Only an incomplete first line can continue after a newline.
            if data is not None and exc.pos == len(raw):
                pending.append(data)
            continue
        if isinstance(event, dict):
            yield event


async def post_json(
    url: str, *, headers: dict[str, str], payload: dict[str, Any], base_url: str = "", timeout: float | None = None
) -> dict[str, Any]:
    c = client(base_url or _origin(url))
    try:
        resp = await c.post(url, headers=headers, json=payload, timeout=timeout or DEFAULT_TIMEOUT)
    except httpx.TransportError as exc:
        raise plain_transport_error(exc, url) from exc
    if resp.status_code >= 400:
        raise http_error(resp.status_code, httpx.URL(url).host, resp.content)
    try:
        return resp.json()
    except ValueError:
        raise ProviderError(
            f"{httpx.URL(url).host} answered with something unreadable (not JSON). Try again.",
            code="bad_reply",
        ) from None
