"""Connection test + gateway/proxy audit: plain, classified failures."""

import asyncio
import json
import socket
import ssl

import httpx
import pytest

from freefall.config import Config, ensure_loopback_no_proxy, proxy_for_url
from freefall.connection import check_provider
from freefall.providers._http import http_error, plain_transport_error, sse_json
from freefall.providers.base import ProviderError


class Stub:
    base_url = "https://openrouter.ai/api/v1"

    def __init__(self, chunks=(), error=None):
        self.chunks, self.error = chunks, error

    async def stream(self, messages, **kw):
        if self.error:
            raise self.error
        for c in self.chunks:
            yield c


def run(coro):
    return asyncio.run(coro)


# ------------------------------------------------------------------ proxy env
def test_no_proxy_gains_loopback_only_when_a_proxy_is_set():
    env = {"HTTPS_PROXY": "http://proxy:3128", "NO_PROXY": "example.com"}
    ensure_loopback_no_proxy(env)
    assert env["NO_PROXY"] == "example.com,127.0.0.1,localhost,::1"
    assert env["no_proxy"] == "127.0.0.1,localhost,::1"
    ensure_loopback_no_proxy(env)  # idempotent
    assert env["NO_PROXY"].count("127.0.0.1") == 1
    plain = {}
    ensure_loopback_no_proxy(plain)
    assert plain == {}
    # Bracketed IPv6 in NO_PROXY crashes httpx's proxy-pattern parsing.
    env = {"HTTPS_PROXY": "http://proxy:3128", "NO_PROXY": "localhost,[::1]"}
    ensure_loopback_no_proxy(env)
    assert "[::1]" not in env["NO_PROXY"] and "::1" in env["NO_PROXY"].split(",")


def test_proxy_for_url_respects_scheme_no_proxy_and_loopback():
    env = {"HTTPS_PROXY": "http://p:3128", "HTTP_PROXY": "http://h:3128", "NO_PROXY": "openrouter.ai,.corp"}
    assert proxy_for_url("https://api.example.com/v1", env) == "http://p:3128"
    assert proxy_for_url("http://api.example.com/v1", env) == "http://h:3128"
    assert proxy_for_url("https://openrouter.ai/api/v1", env) is None
    assert proxy_for_url("https://x.corp/v1", env) is None
    assert proxy_for_url("http://127.0.0.1:11434/v1", env) is None
    assert proxy_for_url("http://localhost:8765/v1/session", env) is None
    assert proxy_for_url("https://api.example.com", {"ALL_PROXY": "socks5://p:1080"}) == "socks5://p:1080"


def test_api_key_is_stripped(monkeypatch):
    monkeypatch.setenv("OPENROUTER_API_KEY", "  sk-or-test \n")
    assert Config().api_key("openrouter") == "sk-or-test"
    monkeypatch.setenv("OPENROUTER_API_KEY", "   ")
    assert Config().api_key("openrouter") is None


# ------------------------------------------------------------- plain failures
@pytest.mark.parametrize(
    "status,code,words",
    [
        (401, "bad_key", "rejected the API key"),
        (402, "no_credits", ":free model"),
        (404, "model_not_found", "model not found"),
        (429, "rate_limited", "rate limited"),
        (503, "provider_down", "having trouble"),
    ],
)
def test_http_statuses_are_plain_and_classified(status, code, words):
    err = http_error(status, "openrouter.ai", b'{"error":{"message":"detail"}}')
    assert err.code == code and err.status == status and words in str(err)


def test_transport_failures_are_plain_and_classified():
    url = "https://openrouter.ai/api/v1/chat/completions"
    dns = httpx.ConnectError("dns", request=httpx.Request("POST", url))
    dns.__cause__ = socket.gaierror(-2, "Name or service not known")
    err = plain_transport_error(dns, url)
    assert err.code == "no_internet" and "no internet" in str(err)
    tls = httpx.ConnectError("tls", request=httpx.Request("POST", url))
    tls.__cause__ = ssl.SSLError("certificate verify failed")
    assert plain_transport_error(tls, url).code == "tls"
    proxy = httpx.ProxyError("refused", request=httpx.Request("POST", url))
    err = plain_transport_error(proxy, url)
    assert err.code == "proxy" and "HTTPS_PROXY" in str(err)
    local = plain_transport_error(
        httpx.ConnectError("refused", request=httpx.Request("POST", "http://127.0.0.1:11434/v1")),
        "http://127.0.0.1:11434/v1/chat/completions",
    )
    assert local.code == "local_unreachable" and "local model server" in str(local)
    slow = plain_transport_error(httpx.ReadTimeout("slow", request=httpx.Request("POST", url)), url)
    assert slow.code == "timeout"


def test_429_long_retry_after_is_reported_not_slept(monkeypatch):
    import freefall.providers._http as http

    def handler(request):
        return httpx.Response(429, headers={"retry-after": "30"}, json={"error": {"message": "slow down"}})

    transport = httpx.MockTransport(handler)
    real_client = http.client

    async def check():
        c = httpx.AsyncClient(transport=transport)
        monkeypatch.setattr(http, "client", lambda base_url="": c)
        try:
            with pytest.raises(ProviderError) as exc:
                async for _ in sse_json(
                    "https://openrouter.ai/api/v1/chat/completions",
                    headers={},
                    payload={},
                    base_url="https://openrouter.ai/api/v1",
                ):
                    pass
            assert exc.value.code == "rate_limited" and "30 s" in str(exc.value)
        finally:
            monkeypatch.setattr(http, "client", real_client)
            await c.aclose()

    run(check())


# ------------------------------------------------------------- connection test
def test_check_provider_ok_and_empty():
    cfg = Config()
    ok = run(check_provider(cfg, "openrouter:x:free", provider=Stub(["ok"])))
    assert ok["ok"] and ok["internet"] is True and ok["key_valid"] is True and ok["model_reply"] == "ok"
    empty = run(check_provider(cfg, "openrouter:x:free", provider=Stub(["  "])))
    assert empty["code"] == "empty_reply" and empty["internet"] is True and empty["key_valid"] is True


@pytest.mark.parametrize(
    "error,code,internet,key_valid",
    [
        (ProviderError("no internet", code="no_internet"), "no_internet", False, None),
        (ProviderError("bad key", code="bad_key", status=401), "bad_key", True, False),
        (ProviderError("credits", code="no_credits", status=402), "no_credits", True, True),
        (ProviderError("busy", code="rate_limited", status=429), "rate_limited", True, True),
    ],
)
def test_check_provider_classifies(error, code, internet, key_valid):
    out = run(check_provider(Config(), "openrouter:x", provider=Stub(error=error)))
    assert out["code"] == code and out["internet"] is internet and out["key_valid"] is key_valid
    assert set(out) == {
        "ok",
        "code",
        "internet",
        "key_valid",
        "model_reply",
        "plain_reason",
        "provider",
        "latency_ms",
        "first_token_ms",
    }


def test_check_provider_no_key_and_bad_spec(monkeypatch):
    monkeypatch.delenv("OPENROUTER_API_KEY", raising=False)
    out = run(check_provider(Config()))
    assert out["code"] == "no_key" and out["key_valid"] is False and out["internet"] is None
    out = run(check_provider(Config(), "openrouter:"))
    assert out["code"] == "bad_spec"


def test_doctor_check_provider_json(capsys, monkeypatch):
    from freefall.cli import build_parser

    monkeypatch.delenv("OPENROUTER_API_KEY", raising=False)
    args = build_parser().parse_args(["doctor", "--check-provider", "--json"])
    assert args.func(args) == 1
    out = json.loads(capsys.readouterr().out)
    assert out["code"] == "no_key" and out["provider"].startswith("openrouter:")
    args = build_parser().parse_args(["doctor", "--check-provider", "--json", "--provider", "fake:demo"])
    assert args.func(args) == 0
    assert json.loads(capsys.readouterr().out)["ok"] is True
