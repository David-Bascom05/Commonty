# Every relative link in the repository's Markdown names a file or folder that exists
import os
import re
import sys

root = sys.argv[1]
broken = []
for folder, dirs, files in os.walk(root):
    dirs[:] = [d for d in dirs if not d.startswith(".")]
    for name in files:
        if not name.endswith(".md"):
            continue
        path = os.path.join(folder, name)
        text = re.sub(r"```.*?```", "", open(path).read(), flags=re.S)
        for target in re.findall(r"\]\(([^)\s]+)\)", text):
            if re.match(r"[a-z]+:|#", target):
                continue
            if not os.path.exists(os.path.join(folder, target.split("#")[0])):
                broken.append(f"{os.path.relpath(path, root)}: {target}")
print("\n".join(broken) or "all links resolve")
sys.exit(1 if broken else 0)
