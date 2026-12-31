"""NPUTune 压测负载生成器（不依赖 NPUTune 内部模块）。

用法：
    python load_gen.py --mode cpu   --seconds 30 --workers 4
    python load_gen.py --mode npu   --seconds 30
    python load_gen.py --mode mixed --seconds 30 --workers 4

说明：
- cpu：启动多个进程做整数/浮点混合忙循环，直到时长结束。
- npu：在临时目录生成一个 12 层 64 通道 3x3 Conv+ReLU 的 ONNX 网络，
  用 onnxruntime 的 OpenVINOExecutionProvider(device_type=NPU) 连续推理。
  需要 onnx、numpy、onnxruntime（带 OpenVINO EP）与 Intel NPU；不可用时退出码 2 并打印 NPU_UNAVAILABLE。
- mixed：先完成 NPU 会话编译/预热，再同时启动 CPU 忙循环与 NPU 推理循环，使两路负载真正重叠。
"""
from __future__ import annotations

import argparse
import os
import sys
import tempfile
import time
import multiprocessing as mp


def cpu_worker(stop_at: float, worker_id: int) -> None:
    # 整数/浮点混合运算，避免被优化掉
    x = 1.000001 + worker_id * 0.0001
    acc = 0
    while time.time() < stop_at:
        for i in range(20000):
            acc += (i * 2654435761) & 0xFFFFFFFF
            x = x * 1.0000001 + 0.0000003
        if x > 1e6:
            x = 1.0 + (acc & 0xFFFF) * 1e-6


def build_npu_model(path: str) -> None:
    import numpy as np
    import onnx
    from onnx import TensorProto, helper

    rng = np.random.default_rng(42)
    nodes = []
    inits = []
    inp = helper.make_tensor_value_info("x", TensorProto.FLOAT, [1, 1, 56, 56])
    cur = "x"
    c = 64
    for i in range(12):
        cin = 1 if i == 0 else c
        w = helper.make_tensor(
            f"W{i}", TensorProto.FLOAT, [c, cin, 3, 3],
            (rng.standard_normal((c, cin, 3, 3)).astype(np.float32) * 0.02).ravel(),
        )
        b = helper.make_tensor(f"B{i}", TensorProto.FLOAT, [c], np.zeros(c, dtype=np.float32))
        inits += [w, b]
        nodes.append(helper.make_node("Conv", [cur, f"W{i}", f"B{i}"], [f"c{i}"], kernel_shape=[3, 3], pads=[1, 1, 1, 1]))
        nodes.append(helper.make_node("Relu", [f"c{i}"], [f"r{i}"]))
        cur = f"r{i}"
    out = helper.make_tensor_value_info(cur, TensorProto.FLOAT, [1, c, 56, 56])
    graph = helper.make_graph(nodes, "nputune_load", [inp], [out], initializer=inits)
    model = helper.make_model(graph, opset_imports=[helper.make_opsetid("", 17)])
    # onnx 1.24 默认 IR 14，而 ONNX Runtime 1.24.1 最高支持 IR 13
    model.ir_version = 10
    onnx.save(model, path)


def prepare_dll_dirs() -> None:
    """把 OpenVINO NPU 运行库目录加入 Windows DLL 搜索路径（provider 依赖 openvino.dll）。"""
    from pathlib import Path

    cands = []
    for env_name in ("NPUTUNE_ORT_RUNTIME", "ORT_RUNTIME_DIR"):
        if os.environ.get(env_name):
            cands.append(Path(os.environ[env_name]))
    cands.append(Path(__file__).resolve().parent.parent / "build" / "ort_npu_runtime")
    for c in cands:
        try:
            if (c / "onnxruntime.dll").exists():
                if hasattr(os, "add_dll_directory"):
                    os.add_dll_directory(str(c))
                os.environ["PATH"] = str(c) + os.pathsep + os.environ.get("PATH", "")
                return
        except Exception:  # noqa: BLE001
            pass


def run_npu(seconds: float, model_path: str | None, on_ready=None) -> tuple[bool, str]:
    try:
        prepare_dll_dirs()
        import numpy as np
        import onnxruntime as ort
    except Exception as exc:  # noqa: BLE001
        return False, f"NPU_UNAVAILABLE: 缺少 onnxruntime/onnx/numpy ({exc})"
    try:
        path = model_path or os.path.join(tempfile.gettempdir(), "nputune_load_conv12.onnx")
        if model_path is None or not os.path.exists(path):
            build_npu_model(path)
        so = ort.SessionOptions()
        so.intra_op_num_threads = 1
        so.inter_op_num_threads = 1
        sess = ort.InferenceSession(path, sess_options=so, providers=[("OpenVINOExecutionProvider", {"device_type": "NPU"})])
        providers = sess.get_providers()
        if "OpenVINOExecutionProvider" not in providers:
            return False, f"NPU_UNAVAILABLE: 会话未使用 OpenVINOExecutionProvider（实际 {providers}）"
        x = np.zeros((1, 1, 56, 56), dtype=np.float32)
        sess.run(None, {"x": x})  # 预热并确认能推理
        if on_ready is not None:
            on_ready()
        start = time.perf_counter()
        stop_at = start + seconds
        iters = 0
        while time.perf_counter() < stop_at:
            sess.run(None, {"x": x})
            iters += 1
        elapsed = max(time.perf_counter() - start, 1e-6)
        return True, f"NPU providers={providers} iters={iters} elapsed={elapsed:.2f}s ips={iters / elapsed:.2f}"
    except Exception as exc:  # noqa: BLE001
        return False, f"NPU_UNAVAILABLE: {exc}"


def main() -> int:
    ap = argparse.ArgumentParser(description="NPUTune 压测负载生成器")
    ap.add_argument("--mode", choices=["cpu", "npu", "mixed"], default="cpu")
    ap.add_argument("--seconds", type=float, default=30.0)
    ap.add_argument("--workers", type=int, default=max(1, (os.cpu_count() or 4) // 2))
    ap.add_argument("--npu-model", default="", help="可选：自定义 ONNX 模型路径（默认生成 12 层 Conv 网络）")
    args = ap.parse_args()
    if args.seconds <= 0:
        print("seconds 必须大于 0", file=sys.stderr)
        return 2

    procs: list[mp.Process] = []
    started_cpu = False

    def start_cpu() -> None:
        nonlocal started_cpu
        if started_cpu:
            return
        stop_at = time.time() + args.seconds
        for i in range(max(1, args.workers)):
            p = mp.Process(target=cpu_worker, args=(stop_at, i), daemon=True)
            p.start()
            procs.append(p)
        started_cpu = True
        print(f"CPU load started: workers={len(procs)} seconds={args.seconds}")

    rc = 0
    if args.mode == "cpu":
        start_cpu()
    elif args.mode == "npu":
        ok, note = run_npu(args.seconds, args.npu_model or None)
        print(note)
        if not ok:
            return 2
    else:  # mixed：NPU 会话就绪后再启动 CPU，确保两路负载重叠
        ok, note = run_npu(args.seconds, args.npu_model or None, on_ready=start_cpu)
        print(note)
        if not ok:
            print("mixed: NPU 不可用，仅 CPU 负载继续")
            start_cpu()

    for p in procs:
        p.join(timeout=args.seconds + 20.0)
        if p.is_alive():
            p.terminate()
    print("load generator done")
    return rc


if __name__ == "__main__":
    mp.freeze_support()
    sys.exit(main())
