#!/usr/bin/env python3
# By hand: a GPU
"""LoRA fine-tune of a small decision model on monty-gen's examples.

Loss is on the target only: the prompt (the screen, the lists, the message) is
context, not something the model should learn to write. Plain PyTorch loop, no
trainer library. Run on a box GPU; not run in CI or in cloud sessions.
"""
import argparse
import json
import random


def load(path):
    rows = []
    with open(path) as f:
        for line in f:
            line = line.strip()
            if line:
                rows.append(json.loads(line))
    return rows


def encode(tok, ex, max_len):
    """token ids and labels: -100 over the prompt, the target (and end) learned"""
    p = tok(ex["prompt"], add_special_tokens=False)["input_ids"]
    t = tok(ex["target"], add_special_tokens=False)["input_ids"] + [tok.eos_token_id]
    ids = (p + t)[-max_len:]
    labels = ([-100] * len(p) + t)[-max_len:]
    return ids, labels


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--base", required=True, help="Hugging Face id or local path of the base model")
    ap.add_argument("--data", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--epochs", type=int, default=2)
    ap.add_argument("--lr", type=float, default=2e-4)
    ap.add_argument("--rank", type=int, default=16)
    ap.add_argument("--batch", type=int, default=8)
    ap.add_argument("--max-len", type=int, default=2048)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--dry-run", action="store_true", help="tokenise and report lengths, train nothing")
    a = ap.parse_args()

    import torch
    from transformers import AutoModelForCausalLM, AutoTokenizer

    random.seed(a.seed)
    torch.manual_seed(a.seed)
    tok = AutoTokenizer.from_pretrained(a.base)
    rows = load(a.data)
    data = [encode(tok, r, a.max_len) for r in rows]
    n_target = sum(sum(1 for x in l if x != -100) for _, l in data)
    print(f"{len(data)} examples, {n_target} target tokens, longest {max(len(i) for i, _ in data)}")
    if a.dry_run:
        return

    from peft import LoraConfig, get_peft_model

    model = AutoModelForCausalLM.from_pretrained(a.base, torch_dtype=torch.bfloat16, device_map="auto")
    model = get_peft_model(
        model,
        LoraConfig(r=a.rank, lora_alpha=2 * a.rank, lora_dropout=0.05, target_modules="all-linear", task_type="CAUSAL_LM"),
    )
    model.print_trainable_parameters()
    opt = torch.optim.AdamW([p for p in model.parameters() if p.requires_grad], lr=a.lr)
    steps = a.epochs * ((len(data) + a.batch - 1) // a.batch)
    sched = torch.optim.lr_scheduler.LambdaLR(opt, lambda s: max(0.0, 1.0 - s / max(1, steps)))
    pad = tok.pad_token_id if tok.pad_token_id is not None else tok.eos_token_id
    model.train()
    step = 0
    for epoch in range(a.epochs):
        random.shuffle(data)
        for i in range(0, len(data), a.batch):
            chunk = data[i : i + a.batch]
            width = max(len(x) for x, _ in chunk)
            ids = torch.tensor([x + [pad] * (width - len(x)) for x, _ in chunk])
            lab = torch.tensor([y + [-100] * (width - len(y)) for _, y in chunk])
            att = torch.tensor([[1] * len(x) + [0] * (width - len(x)) for x, _ in chunk])
            dev = next(model.parameters()).device
            out = model(input_ids=ids.to(dev), attention_mask=att.to(dev), labels=lab.to(dev))
            out.loss.backward()
            torch.nn.utils.clip_grad_norm_(model.parameters(), 1.0)
            opt.step()
            sched.step()
            opt.zero_grad()
            step += 1
            if step % 20 == 0:
                print(f"epoch {epoch} step {step}/{steps} loss {out.loss.item():.4f}")
    model.save_pretrained(a.out)
    print("adapter saved to", a.out)


if __name__ == "__main__":
    main()
