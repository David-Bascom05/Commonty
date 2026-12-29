"""The recordings speed.sh says: LibriSpeech's, one by one for 5 s and joined for 15, 30 and 60 s, each with its words beside it.
speed_speech.py <parquet> <folder>"""
import io
import sys
from pathlib import Path

import pyarrow.parquet
import soundfile

# a name: the chapter, and the first and last recording of it
SAID = {
    "05-0": ("1272-128104", 1, 1), "05-1": ("1272-128104", 10, 10), "05-2": ("1272-135031", 3, 3),
    "05-3": ("1272-141231", 4, 4), "05-4": ("1272-141231", 7, 7), "05-5": ("1272-141231", 19, 19),
    "15-0": ("1272-141231", 3, 5), "15-1": ("1272-141231", 6, 8), "15-2": ("1272-141231", 10, 11), "15-3": ("1272-141231", 13, 15),
    "30-0": ("1272-128104", 5, 8), "30-1": ("1272-128104", 11, 14), "30-2": ("1272-135031", 5, 11),
    "60-0": ("1272-128104", 8, 14), "60-1": ("1272-135031", 0, 9), "60-2": ("1272-141231", 21, 29),
}

rows = {r["id"]: r for r in pyarrow.parquet.read_table(sys.argv[1]).to_pylist()}
for name, (chapter, first, last) in SAID.items():
    parts = [rows[f"{chapter}-{i:04}"] for i in range(first, last + 1)]
    sound = b"".join(soundfile.read(io.BytesIO(p["audio"]["bytes"]), dtype="int16")[0].tobytes() for p in parts)
    with soundfile.SoundFile(Path(sys.argv[2], name + ".wav"), "w", 16000, 1, "PCM_16") as f:
        f.buffer_write(sound, dtype="int16")
    Path(sys.argv[2], name + ".txt").write_text(" ".join(p["text"] for p in parts))
