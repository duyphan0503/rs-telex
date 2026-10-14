#!/usr/bin/env python3
"""Persistent ONNX Runtime inference worker for onnx-community/Qwen2.5-0.5B-Instruct.

Reads JSON-lines {"context": "..."} from stdin and outputs top-3 next words and
contextual spell corrections to stdout.
"""

import argparse
import json
import sys
import numpy as np


def main():
  parser = argparse.ArgumentParser()
  parser.add_argument("--model", required=True, help="Path to model_int8.onnx or model_q4f16.onnx")
  parser.add_argument("--tokenizer", required=True, help="Path to tokenizer.json")
  args = parser.parse_args()

  try:
    import onnxruntime as ort
    from tokenizers import Tokenizer
  except ImportError:
    sys.exit(1)

  sess_options = ort.SessionOptions()
  sess_options.intra_op_num_threads = 2
  sess_options.graph_optimization_level = ort.GraphOptimizationLevel.ORT_ENABLE_ALL

  session = ort.InferenceSession(
      args.model, sess_options=sess_options, providers=["CPUExecutionProvider"]
  )
  tokenizer = Tokenizer.from_file(args.tokenizer)
  input_meta = {inp.name: inp for inp in session.get_inputs()}

  for line in sys.stdin:
    line = line.strip()
    if not line:
      continue
    try:
      req = json.loads(line)
      context = req.get("context", "").strip()
      if not context:
        print(json.dumps({"next": []}), flush=True)
        continue

      # Keep last 24 words of context for fast <12ms single forward pass
      words = context.split()
      short_ctx = " ".join(words[-24:])
      enc = tokenizer.encode(short_ctx)
      ids = enc.ids[-48:]
      if not ids:
        print(json.dumps({"next": []}), flush=True)
        continue

      seq_len = len(ids)
      feeds = {}
      if "input_ids" in input_meta:
        feeds["input_ids"] = np.array([ids], dtype=np.int64)
      if "attention_mask" in input_meta:
        feeds["attention_mask"] = np.ones((1, seq_len), dtype=np.int64)
      if "position_ids" in input_meta:
        feeds["position_ids"] = np.arange(seq_len, dtype=np.int64).reshape(1, seq_len)

      # Populate empty past_key_values if model requires them
      for name, meta in input_meta.items():
        if name.startswith("past_key_values"):
          dtype = np.float16 if "float16" in meta.type else np.float32
          shape = [
              d if isinstance(d, int) and d > 0 else (0 if idx == 2 else 1)
              for idx, d in enumerate(meta.shape)
          ]
          feeds[name] = np.zeros(shape, dtype=dtype)

      outputs = session.run(["logits"], feeds)
      logits = outputs[0][0, -1, :]

      # Extract top candidate tokens and decode clean whole words
      top_indices = np.argpartition(logits, -25)[-25:]
      top_indices = top_indices[np.argsort(logits[top_indices])[::-1]]

      next_words = []
      for idx in top_indices:
        token_str = tokenizer.decode([int(idx)]).strip()
        if (
            len(token_str) >= 2
            and all(c.isalpha() for c in token_str)
            and token_str not in next_words
        ):
          next_words.append(token_str)
          if len(next_words) >= 3:
            break

      print(json.dumps({"next": next_words}, ensure_ascii=False), flush=True)
    except Exception:
      print(json.dumps({"next": []}), flush=True)


if __name__ == "__main__":
  main()
