# Orbit API & Local Model Setup Guide

Powered by **Traya Yukti Core**

Orbit (`v0.3.0`) supports cloud AI providers, local OpenAI-compatible runtimes, and a zero-network scripted **Demo** mode.

## Credential Security Rules
- All API credentials are stored in **Windows Credential Manager** (`CRED_TYPE_GENERIC`, `CRED_PERSIST_LOCAL_MACHINE`), never in `settings.json`, command-line arguments, logs, or source code.
- When launching the local brain child process (`python.exe -B -m freefall.cli serve`), keys are passed only in the child environment block (`brainKeyAccounts`) and wiped from buffers after creation.
- Provider credentials are verified off the UI thread via WinHTTP **before** saving. Invalid credentials (`INVALID_KEY` / HTTP 401, `ACCESS_DENIED` / HTTP 403, `MODEL_UNAVAILABLE` / HTTP 404) are rejected while preserving any previously stored working key.

## Supported Providers

| Provider | Env Var Account | Default Model | Notes |
|---|---|---|---|
| **OpenRouter** | `OPENROUTER_API_KEY` | `google/gemini-3.1-flash-lite` | Multi-model routing via `openrouter.ai/keys` |
| **OpenAI** | `OPENAI_API_KEY` | `gpt-6-luna` | Required for optional cloud TTS/STT and cloud safety decider when enabled |
| **Anthropic** | `ANTHROPIC_API_KEY` | `claude-haiku-5-5` | Vision & tool-capable desktop planning |
| **Gemini** | `GEMINI_API_KEY` | `gemini-3.1-flash-lite` | Supports vision and Live mode (`gemini-live:gemini-4-live`) |
| **DeepSeek** | `DEEPSEEK_API_KEY` | `deepseek-flash` | Vision availability depends on selected model |
| **Local (Ollama)** | None | `qwen2.5vl:7b` | Local endpoint default `http://127.0.0.1:11434/v1` |
| **LM Studio** | None | `qwen2.5-vl-7b-instruct` | Local server default `http://127.0.0.1:1234/v1` |
| **Local OpenAI-Compatible** | None | `local-vision` | Custom local/private OpenAI-compatible HTTP endpoint |
| **ChatGPT plan** | None | `default` | Uses locally authenticated `codex` CLI (`codex login`) |
| **Demo** | None | `demo` | Scripted offline tour; Dry-run or Guide only; no network traffic |

## Configuring a Cloud Provider
1. Open **Orbit Settings → AI & Models** (`Ctrl+Shift+Space` → **Settings**).
2. Under **API Keys (Windows Credential Manager)**, paste your provider key (use **Show** to inspect if needed) and click **Test** or **Save**.
3. Wait for the background check to report `READY` or `AUTHENTICATED`.
4. If you are temporarily offline (`OFFLINE`, `NETWORK_ERROR`, `TIMEOUT`) and already verified your key, click **Force Save** to store it without online verification.
5. Select your **Provider** and **Model**, then click **Check connection** to confirm model availability and inspect capability pills (`Text`, `Vision`, `Streaming`, `Structured`, `Tools`, `Local`).

## Configuring Local Models (Ollama / LM Studio)
1. Start Ollama (`ollama serve`, default `http://127.0.0.1:11434/v1`) or LM Studio local server (`http://127.0.0.1:1234/v1`).
2. Ensure a vision-capable model (for example `qwen2.5vl:7b`) is installed so Orbit can interpret screenshots.
3. In **Settings → AI & Models**, set **Provider** to `Local`, `LM Studio`, or `Local OpenAI-Compatible`.
4. Verify **Endpoint URL** and click **Detect installed local models** to populate the model autocomplete dropdown.
5. **Local Privacy Note:** Choosing a local vision model keeps planner and screen frames local only when local speech-to-text (`Voice stays on this PC`) and offline system TTS (`On this PC (Windows Speech)`) are also selected.
