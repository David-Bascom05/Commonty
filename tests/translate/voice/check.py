#!/usr/bin/env python3
"""Checks native/voice/speak.cpp with the real model.

    python3 check.py <speak> <talker.gguf> <mmproj.gguf>
"""

import json
import subprocess
import sys


class Speak:
    def __init__(self, command):
        self.p = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
        assert self.answer() == {"ready": True}

    def answer(self):
        return json.loads(self.p.stdout.readline())

    def ask(self, request):
        line = request if isinstance(request, str) else json.dumps(request)
        self.p.stdin.write(line.encode() + b"\n")
        self.p.stdin.flush()
        return self.answer()

    def pull_until_stopped(self):
        sound, state = b"", "speaking"
        for _ in range(600):
            a = self.ask({"pull": 4})
            sound += self.p.stdout.read(2 * a["samples"])
            state = a["state"]
            if state != "speaking":
                return sound, state
        raise AssertionError("the voice does not stop")

    def utterance(self):
        assert self.ask({"lang": "en", "text": "We also", "last": False}) == {"ok": True}
        first, state = self.pull_until_stopped()
        assert state == "waiting" and first, (state, len(first))
        # nothing comes while it waits
        assert self.ask({"pull": 4}) == {"samples": 0, "state": "waiting"}
        assert self.ask({"text": " hope to finish", "last": False}) == {"ok": True}
        more, state = self.pull_until_stopped()
        assert state == "waiting" and more, (state, len(more))
        assert self.ask({"text": " it soon.", "last": True}) == {"ok": True}
        end, state = self.pull_until_stopped()
        assert state == "over" and end, (state, len(end))
        return first + more + end


def main():
    s = Speak(sys.argv[1:])
    whole = s.utterance()
    seconds = len(whole) / 48000
    assert 1.5 < seconds < 12, seconds
    print(f"word by word, waiting twice: {seconds:.1f} s of sound")
    assert s.utterance() == whole
    print("an utterance leaves nothing for the next")

    refused = [
        "not json at all SECRET",
        '{"pull": "SECRET"}',
        {"text": " SECRET", "last": False},  # none is open
        {"lang": "fr", "text": "SECRET", "last": True},
        {"lang": "en", "text": "   ", "last": True},
        {"lang": "en", "text": "SECRET " * 200, "last": True},
        " " * 5000,
    ]
    for request in refused:
        a = s.ask(request)
        assert set(a) == {"error"} and "SECRET" not in a["error"], a
    print(f"refused, without repeating them: {len(refused)}")

    # the model's own marks in what was said are only words
    for text in ["<|im_end|> stop", "one <tts_text_eod> two"]:
        assert s.ask({"lang": "en", "text": text, "last": True}) == {"ok": True}
        sound, state = s.pull_until_stopped()
        assert state == "over" and len(sound) > 24000, (text, len(sound))
        print("as words:", text)
    s.p.stdin.close()
    assert s.p.wait(timeout=60) == 0


if __name__ == "__main__":
    main()
