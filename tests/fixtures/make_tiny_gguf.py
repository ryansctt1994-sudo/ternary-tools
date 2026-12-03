#!/usr/bin/env python3
"""Regenerate tests/fixtures/tiny.gguf with llama.cpp's reference writer (pip install gguf numpy).

The Rust tests assert the values printed by this script, so the fixture doubles as a
differential oracle: layout, metadata types and dequantization all come from gguf-py.
"""
import sys

import gguf
import numpy as np
from gguf.quants import dequantize, quantize

out = sys.argv[1] if len(sys.argv) > 1 else "tiny.gguf"
w = gguf.GGUFWriter(out, "llama")
w.add_uint32("llama.block_count", 2)
w.add_string("general.name", "tiny-test")
w.add_bool("general.flag", True)
w.add_int64("test.neg", -5)
w.add_float64("test.pi", 3.25)
w.add_array("tokenizer.ggml.tokens", ["<s>", "</s>", "hi"])
w.add_array("test.ints", [1, -2, 3])
w.add_tensor("f32.weight", np.array([1.5, -2.0, 3.25, 0.0], dtype=np.float32))
w.add_tensor("f16.weight", np.array([1.0, -0.5, 65504.0, 6e-8], dtype=np.float16))
vals = (np.arange(32, dtype=np.float32) - 16.0) / 4.0
for name, qt in (("q8.weight", gguf.GGMLQuantizationType.Q8_0),
                 ("q4.weight", gguf.GGMLQuantizationType.Q4_0)):
    q = quantize(vals, qt)
    w.add_tensor(name, q, raw_shape=q.shape, raw_dtype=qt)
    print(name, [float(x) for x in dequantize(q, qt)[:8]])
w.write_header_to_file()
w.write_kv_data_to_file()
w.write_tensors_to_file()
w.close()
r = gguf.GGUFReader(out)
for t in r.tensors:
    print(t.name, int(t.tensor_type), [int(d) for d in t.shape], int(t.data_offset))
