"""生成 NPUTune 0.2.0 的 ONNX 小型 GRU 策略骨干模型（可复现）。

模型结构：
  features [1, 1, 14]  当前状态特征（NPU/GPU/视频/CPU/功耗/温度/供电/区间/负载类别）
  h_in     [1, 1, 16]  GRU 隐状态
  GRU(hidden=16, linear_before_reset=1) -> y_h [1, 1, 16]

输出层（线性 30->5 + softmax）不放进 ONNX，而由 Rust 侧保存并在线微调，
这样在线学习只需更新很小的最后一层权重，推理主干仍由 ONNX Runtime 执行。
GRU 相比 0.1.x 的 LSTM 少一个细胞状态、参数量更小、单步推理更轻。
"""
import os
import numpy as np
import onnx
from onnx import TensorProto, helper, numpy_helper

INPUT_DIM = 14
HIDDEN = 16
HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "rust", "crates", "nputune-core", "assets", "nputune_gru_h16.onnx")


def build_model(seed: int = 42) -> onnx.ModelProto:
    rng = np.random.RandomState(seed)
    # 小权重初始化，保证初始状态稳定；ONNX GRU 门顺序 z, r, h
    W = (rng.randn(1, 3 * HIDDEN, INPUT_DIM) * 0.20).astype(np.float32)
    R = (rng.randn(1, 3 * HIDDEN, HIDDEN) * 0.20).astype(np.float32)
    # B = [Wb, Rb]，形状 [1, 6*HIDDEN]；更新门偏置略负，便于保留历史状态
    B = np.zeros((1, 6 * HIDDEN), dtype=np.float32)
    B[0, 0:HIDDEN] = -0.3

    inits = [
        numpy_helper.from_array(W, "W"),
        numpy_helper.from_array(R, "R"),
        numpy_helper.from_array(B, "B"),
    ]
    inputs = [
        helper.make_tensor_value_info("features", TensorProto.FLOAT, [1, 1, INPUT_DIM]),
        helper.make_tensor_value_info("h_in", TensorProto.FLOAT, [1, 1, HIDDEN]),
    ]
    outputs = [
        helper.make_tensor_value_info("Y", TensorProto.FLOAT, [1, 1, 1, HIDDEN]),
        helper.make_tensor_value_info("y_h", TensorProto.FLOAT, [1, 1, HIDDEN]),
    ]
    gru = helper.make_node(
        "GRU",
        inputs=["features", "W", "R", "B", "", "h_in"],
        outputs=["Y", "y_h"],
        hidden_size=HIDDEN,
        direction="forward",
        linear_before_reset=1,
        name="gru_backbone",
    )
    graph = helper.make_graph([gru], "nputune_gru_h16", inputs, outputs, initializer=inits)
    model = helper.make_model(graph, opset_imports=[helper.make_opsetid("", 14)], producer_name="nputune")
    model.ir_version = 8
    onnx.checker.check_model(model)
    return model


if __name__ == "__main__":
    os.makedirs(os.path.dirname(OUT), exist_ok=True)
    m = build_model()
    onnx.save(m, OUT)
    print(f"saved {OUT} ({os.path.getsize(OUT)} bytes)")
