"""生成 NPUTune 的 ONNX 小型 LSTM 策略骨干模型（可复现）。

模型结构：
  features [1, 1, 10]  当前状态特征
  h_in     [1, 1, 16]  LSTM 隐状态
  c_in     [1, 1, 16]  LSTM 细胞状态
  LSTM(hidden=16) -> y_h [1, 1, 16], y_c [1, 1, 16]

输出层（线性 20->5 + softmax）不放进 ONNX，而由 Rust 侧保存并在线微调，
这样在线学习只需更新很小的最后一层权重，推理主干仍由 ONNX Runtime 执行。
"""
import os
import numpy as np
import onnx
from onnx import TensorProto, helper, numpy_helper

INPUT_DIM = 10
HIDDEN = 16
HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "rust", "crates", "nputune-core", "assets", "nputune_lstm_h16.onnx")


def build_model(seed: int = 42) -> onnx.ModelProto:
    rng = np.random.RandomState(seed)
    # 小权重初始化，保证初始状态稳定
    W = (rng.randn(1, 4 * HIDDEN, INPUT_DIM) * 0.25).astype(np.float32)
    R = (rng.randn(1, 4 * HIDDEN, HIDDEN) * 0.25).astype(np.float32)
    B = np.zeros((1, 8 * HIDDEN), dtype=np.float32)
    # ONNX 门顺序 i, o, f, c：遗忘门偏置给 1.0，便于保留历史
    B[0, 2 * HIDDEN:3 * HIDDEN] = 1.0

    inits = [
        numpy_helper.from_array(W, "W"),
        numpy_helper.from_array(R, "R"),
        numpy_helper.from_array(B, "B"),
    ]
    inputs = [
        helper.make_tensor_value_info("features", TensorProto.FLOAT, [1, 1, INPUT_DIM]),
        helper.make_tensor_value_info("h_in", TensorProto.FLOAT, [1, 1, HIDDEN]),
        helper.make_tensor_value_info("c_in", TensorProto.FLOAT, [1, 1, HIDDEN]),
    ]
    outputs = [
        helper.make_tensor_value_info("y_h", TensorProto.FLOAT, [1, 1, HIDDEN]),
        helper.make_tensor_value_info("y_c", TensorProto.FLOAT, [1, 1, HIDDEN]),
    ]
    lstm = helper.make_node(
        "LSTM",
        inputs=["features", "W", "R", "B", "", "h_in", "c_in"],
        outputs=["Y", "y_h", "y_c"],
        hidden_size=HIDDEN,
        direction="forward",
        name="lstm_backbone",
    )
    graph = helper.make_graph([lstm], "nputune_lstm_h16", inputs, outputs, initializer=inits)
    model = helper.make_model(graph, opset_imports=[helper.make_opsetid("", 14)], producer_name="nputune")
    model.ir_version = 8
    onnx.checker.check_model(model)
    return model


if __name__ == "__main__":
    os.makedirs(os.path.dirname(OUT), exist_ok=True)
    m = build_model()
    onnx.save(m, OUT)
    print(f"saved {OUT} ({os.path.getsize(OUT)} bytes)")
