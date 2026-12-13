"""Opt-in, offline, synthetic recall test with an existing trusted ChatML GGUF.

Run from the checkout with python -m tools.long_chat_smoke --model PATH.
Requires optional llama-cpp-python. Does not launch a listener or access the
user's chats. The runner builds the request. llama.cpp performs inference.
"""
from __future__ import annotations

import argparse
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace

from blackchpok_ide.agent import AgentRunner, AgentSession
from blackchpok_ide.chat_store import ChatStore
from blackchpok_ide.config import AgentSettings
from blackchpok_ide.transcript_recall import TranscriptRecall


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--model", required=True, type=Path)
    parser.add_argument("--window", type=int, choices=(8192, 16384, 32768), default=8192)
    args = parser.parse_args()
    if not args.model.is_file():
        parser.error("Provide a local GGUF file.")
    from llama_cpp import Llama

    query = ("Який порт ми обрали для порталу Орбіта? Відповідай лише числом. "
             "Якщо невідомо, напиши UNKNOWN.")
    with TemporaryDirectory() as folder:
        root = Path(folder)
        path = root / "chats.json"
        store = ChatStore(path)
        chat = store.create(workspace=folder)
        store.append("user", "Для локального порталу Орбіта ми обрали порт 48173.")
        store.append_many(chat.id, [("assistant", f"Unrelated build update {i}.")
                                    for i in range(1200)])
        if not store.flush():
            raise RuntimeError("Synthetic transcript save failed")
        del store, chat
        reopened = ChatStore(path)
        model = Llama(model_path=str(args.model), n_ctx=args.window, n_gpu_layers=0,
                      n_threads=4, verbose=False, seed=42, chat_format="chatml")
        passed = True
        for enabled in (False, True):
            runner = AgentRunner.__new__(AgentRunner)
            runner.workspace = root
            runner.agent_settings = AgentSettings(long_chat=enabled)
            runner.session = AgentSession(runner.agent_settings, root)
            runner.session.context_limit = args.window
            runner.session.add_user(query)
            runner.state = SimpleNamespace(private=False)
            runner.transcript_recall = TranscriptRecall(reopened)
            runner._project_chat_id = reopened.active_id
            runner._turn_user_text = query
            request = runner._build_chat_request(SimpleNamespace(base_url="native://local"))
            present = "48173" in str(request)
            result = model.create_chat_completion(messages=request, max_tokens=36, temperature=0)
            answer = result["choices"][0]["message"]["content"].strip()
            correct = answer == "48173"
            print(f"window={args.window} recall={enabled} fact_in_prompt={present} correct={correct}")
            passed = passed and present == enabled and correct == enabled
        return 0 if passed else 1


if __name__ == "__main__":
    raise SystemExit(main())
