"""Connection test: one tiny real request to the configured provider.

The app calls this (via `freefall doctor --check-provider --json`, spawned
with the same environment as the brain) after the user saves a key or picks a
model, and shows `plain_reason` instead of guessing why a task failed. The
result separates the three things users lump together as "not connecting to
internet": no internet/DNS/proxy, a rejected key, and a model that cannot
answer (no credits, rate limited, empty reply).

Shape (all fields always present):
  ok            bool        the model replied with text
  code          str         ok | no_key | bad_key | no_credits | rate_limited
                            | model_not_found | no_internet | proxy | tls
                            | timeout | local_unreachable | empty_reply
                            | provider_down | bad_spec | error
  internet      bool|None   None when not tested / not applicable (local, demo)
  key_valid     bool|None   None when no key is involved or it was not reached
  model_reply   str|None    the reply text, trimmed (never a key)
  plain_reason  str         one sentence for the user
  provider      str         the spec that was tested
  latency_ms    float       whole test
  first_token_ms float|None first reply text, when there was any
"""

from __future__ import annotations

import asyncio
import time
from contextlib import aclosing

from .config import Config, _is_loopback, split_spec
from .providers.base import Message, ProviderError
from .redact import redact

# Vendors that need no API key (local servers, the demo, the ChatGPT plan).
KEYLESS_VENDORS = {"fake", "ollama", "lmstudio", "vllm", "openai-compatible", "chatgpt", "codex"}
# Key vendor per provider vendor when they differ.
KEY_VENDOR = {
    "claude": "anthropic",
    "google": "gemini",
    "gemini-live": "gemini",
    "gemini-computer-use": "gemini",
    "openai-responses": "openai",
    "openai-realtime": "openai",
    "realtime": "openai",
}
VENDOR_LABELS = {
    "openrouter": "OpenRouter",
    "openai": "OpenAI",
    "anthropic": "Anthropic",
    "gemini": "Gemini",
    "deepseek": "DeepSeek",
    "vercel": "Vercel AI Gateway",
}


def _result(spec, code, reason, *, internet=None, key_valid=None, reply=None, latency_ms=0.0, first_token_ms=None):
    return {
        "ok": code == "ok",
        "code": code,
        "internet": internet,
        "key_valid": key_valid,
        "model_reply": reply,
        "plain_reason": reason,
        "provider": spec,
        "latency_ms": round(latency_ms, 1),
        "first_token_ms": None if first_token_ms is None else round(first_token_ms, 1),
    }


async def check_provider(cfg: Config, spec: str | None = None, *, timeout_s: float = 25.0, provider=None) -> dict:
    """Really call the provider with a tiny request and classify the outcome.

    `provider` is an injection point for tests; the app path builds the
    provider from `spec` (default: the configured one) and `cfg`, so base
    URLs and keys come from the brain's own config, never from the caller."""
    spec = (spec or cfg.provider or "").strip()
    vendor, model = split_spec(spec)
    t0 = time.perf_counter()

    def done(code, reason, **kw):
        return _result(spec, code, reason, latency_ms=(time.perf_counter() - t0) * 1000, **kw)

    if provider is None:
        from .providers import VENDORS, get_provider

        if vendor not in VENDORS or (not model and vendor not in ("fake", "chatgpt", "codex")):
            return done(
                "bad_spec", f"No usable model is selected ({spec or 'nothing'}). Pick a model in Settings > Models."
            )
        key_vendor = KEY_VENDOR.get(vendor, vendor)
        if vendor not in KEYLESS_VENDORS and cfg.api_key(key_vendor) is None:
            label = VENDOR_LABELS.get(key_vendor, key_vendor)
            return done(
                "no_key",
                f"No {label} API key is saved yet, so nothing was sent. "
                "Paste the key in Settings > Models, then test again.",
                key_valid=False,
            )
        try:
            provider = get_provider(spec, cfg)
        except Exception as exc:
            return done("bad_spec", redact(f"That model cannot be used: {exc}")[:200])

    local = vendor in ("ollama", "lmstudio", "vllm", "openai-compatible") or _is_loopback(
        getattr(provider, "base_url", "").split("://")[-1].split("/")[0].split(":")[0].strip("[]")
        if getattr(provider, "base_url", "")
        else None
    )
    internet = None if (local or vendor in ("fake", "chatgpt", "codex")) else True
    key_valid = None if vendor in KEYLESS_VENDORS else True

    text = ""
    first_token_ms = None
    try:
        async with asyncio.timeout(timeout_s):
            async with aclosing(provider.stream([Message("user", "Reply with exactly: ok")], max_tokens=256)) as stream:
                async for chunk in stream:
                    if chunk and first_token_ms is None:
                        first_token_ms = (time.perf_counter() - t0) * 1000
                    text += chunk
                    if len(text) > 200:  # enough proof; do not wait for an essay
                        break
    except TimeoutError:
        return done(
            "timeout",
            f"{spec} did not reply within {timeout_s:.0f} s. It may be busy, or the "
            "connection is very slow: check the internet connection and test again.",
            internet=None,
            key_valid=None,
        )
    except ProviderError as exc:
        code = exc.code or "error"
        if code in ("no_internet", "proxy", "tls"):
            return done(code, str(exc), internet=False, key_valid=None)
        if code == "local_unreachable":
            return done(code, str(exc), internet=None, key_valid=None)
        if code == "bad_key":
            return done(code, str(exc), internet=internet, key_valid=False)
        if code == "timeout":
            return done(code, str(exc), internet=internet, key_valid=None)
        # The provider answered, so internet and key both work; the model
        # itself is the problem (credits, throttling, empty reply, ...).
        return done(code, str(exc), internet=internet, key_valid=key_valid)
    except Exception as exc:  # never raise into the app; classify plainly
        return done(
            "error", redact(f"The test failed: {type(exc).__name__}: {exc}")[:200], internet=None, key_valid=None
        )

    reply = " ".join(text.split())[:80]
    if not reply:
        return done(
            "empty_reply",
            f"{spec} answered but returned no text. Pick another model in Settings > Models, or test again.",
            internet=internet,
            key_valid=key_valid,
            first_token_ms=first_token_ms,
        )
    where = "on this computer" if local else "with no network call" if vendor == "fake" else "over the internet"
    return done(
        "ok",
        f"Connected: {spec} replied {where} in {(time.perf_counter() - t0) * 1000:.0f} ms.",
        internet=internet,
        key_valid=key_valid,
        reply=reply,
        first_token_ms=first_token_ms,
    )
