"""离线预训练 NPUTune 0.2.0 的最后一层线性策略头（16+14=30 -> 5），导出 JSON 供 Rust 内嵌。

思路：用与 Rust 0.2.0 controller 一致的启发式规则（含 6 类专项负载识别）生成合成状态样本，
经 ONNX GRU 骨干得到 16 维隐特征，再拼接 14 维归一化特征，训练 softmax 线性层拟合目标档位。
运行时 Rust 继续在线微调这一层：手动纠正是强标签，自动决策是弱反馈。
"""
import json
import os
import numpy as np
import onnxruntime as ort

from make_model import build_model, INPUT_DIM, HIDDEN

HERE = os.path.dirname(os.path.abspath(__file__))
MODEL = os.path.join(HERE, "..", "rust", "crates", "nputune-core", "assets", "nputune_gru_h16.onnx")
OUT_JSON = os.path.join(HERE, "..", "rust", "crates", "nputune-core", "assets", "last_layer_init.json")
LOAD_CLASSES = 6
LAST_IN_DIM = HIDDEN + INPUT_DIM


def clamp(v, lo, hi):
    return max(lo, min(hi, v))


def load_class(npu, cpu, gpu, video):
    if npu >= 8.0:
        return 2  # NPU 推理
    if video >= 12.0:
        return 3  # 视频编解码
    if gpu >= 18.0:
        return 4  # 游戏 / 图形
    if cpu >= 60.0:
        return 5  # 编译 / 渲染
    if npu >= 3.0 or cpu >= 12.0 or gpu >= 4.0 or video >= 3.0:
        return 1  # 轻办公
    return 0  # 空闲


def make_features(npu, package_w, temp, wall, cpu, on_ac, battery, min_lvl, max_lvl, gpu, video, cls):
    f = np.zeros(INPUT_DIM, dtype=np.float32)
    f[0] = clamp(npu, 0, 100) / 100.0
    f[1] = clamp(package_w, 0, 45) / 30.0
    f[2] = clamp((temp - 30.0) / 60.0, 0, 1)
    f[3] = clamp((temp - wall) / 20.0, -1, 1)
    f[4] = clamp(cpu, 0, 100) / 100.0
    f[5] = 1.0 if on_ac else 0.0
    f[6] = clamp(battery, 0, 100) / 100.0
    f[7] = (min_lvl - 1) / 4.0
    f[8] = (max_lvl - 1) / 4.0
    f[9] = cls / (LOAD_CLASSES - 1.0)
    f[10] = clamp(gpu, 0, 100) / 100.0
    f[11] = clamp(video, 0, 100) / 100.0
    f[12] = 1.0 if npu >= 5.0 else 0.0
    f[13] = 1.0 if gpu >= 15.0 else 0.0
    return f


def heuristic_level(npu, package_w, temp, wall, cpu, on_ac, battery, min_lvl, max_lvl, perf_floor, prev_npu, gpu, video, cls):
    """与 Rust controller::heuristic_level 保持一致的规则（均衡倾向 + 专项负载识别）。"""
    delta = npu - prev_npu
    if cls == 0:
        lvl = float(min_lvl)
    elif cls == 1:
        lvl = 2.0
    elif cls == 3:
        lvl = 3.0
    elif cls in (4, 5):
        lvl = max(float(perf_floor), 4.0)
    else:
        load_score = (clamp(npu, 0, 100) / 100.0) * 0.75 + (clamp(cpu, 0, 100) / 100.0) * 0.25
        lvl = 1.0 + load_score * 4.0
        if delta > 25.0:
            lvl += 1.0
        if npu >= 30.0:
            lvl = max(lvl, float(perf_floor))
    if cls != 0:
        if not on_ac:
            lvl -= 0.8
        if battery < 25.0:
            lvl -= 0.5
    over = temp - wall
    if over >= 5.0:
        lvl = float(min_lvl)
    elif over > 0.0:
        lvl -= 1.0 + over * 0.2
    lvl = int(np.floor(lvl + 0.5))
    return int(clamp(lvl, min_lvl, max_lvl))


def gen_scenario(rng, prev_npu):
    cls_target = int(rng.choice([0, 1, 2, 3, 4, 5], p=[0.16, 0.18, 0.24, 0.14, 0.14, 0.14]))
    if cls_target == 0:
        npu = clamp(rng.randn() * 1.0, 0, 2.5)
        cpu = clamp(2.0 + rng.randn() * 2.0, 0, 10)
        gpu = clamp(rng.rand() * 2.0, 0, 3.0)
        video = clamp(rng.rand() * 1.5, 0, 2.0)
    elif cls_target == 1:
        npu = clamp(rng.rand() * 2.5, 0, 2.5)
        cpu = clamp(rng.uniform(13, 45) + rng.randn() * 5, 12, 58)
        gpu = clamp(rng.uniform(2, 12), 0, 16)
        video = clamp(rng.uniform(0, 6), 0, 10)
    elif cls_target == 2:
        npu = clamp(rng.choice([12, 30, 55, 80, 95]) + rng.randn() * 6, 8, 100)
        cpu = clamp(12 + npu * 0.35 + rng.randn() * 8, 0, 80)
        gpu = clamp(rng.rand() * 8, 0, 16)
        video = clamp(rng.rand() * 5, 0, 10)
    elif cls_target == 3:
        npu = clamp(rng.rand() * 3, 0, 2.5)
        video = clamp(rng.uniform(18, 92) + rng.randn() * 5, 12, 100)
        cpu = clamp(rng.uniform(12, 38), 0, 58)
        gpu = clamp(rng.uniform(2, 14), 0, 16)
    elif cls_target == 4:
        npu = clamp(rng.rand() * 3, 0, 2.5)
        video = clamp(rng.rand() * 6, 0, 10)
        gpu = clamp(rng.uniform(22, 95) + rng.randn() * 4, 18, 100)
        cpu = clamp(rng.uniform(18, 58), 0, 58)
    else:
        npu = clamp(rng.rand() * 3, 0, 2.5)
        video = clamp(rng.rand() * 4, 0, 10)
        gpu = clamp(rng.rand() * 12, 0, 16)
        cpu = clamp(rng.uniform(62, 99), 60, 100)
    if rng.random() < 0.25:
        # 平滑过渡，让 GRU 隐状态学习连续负载
        npu = clamp(prev_npu + rng.randn() * 4, 0, 100)
    return npu, cpu, gpu, video


def build_dataset(n=5000, seed=7):
    rng = np.random.RandomState(seed)
    sess = ort.InferenceSession(MODEL, providers=["CPUExecutionProvider"])
    X, Y = [], []
    h = np.zeros((1, 1, HIDDEN), dtype=np.float32)
    prev_npu = 0.0
    for i in range(n):
        npu, cpu, gpu, video = gen_scenario(rng, prev_npu)
        cls = load_class(npu, cpu, gpu, video)
        # 用信号重新计算一次，确保特征与类别完全一致
        cls = load_class(npu, cpu, gpu, video)
        active = max(npu, cpu, gpu, video)
        package_w = clamp(4.0 + active * 0.20 + (cls in (2, 4, 5)) * rng.randn() * 1.5, 1, 40)
        wall = float(rng.choice([75, 80, 85, 90]))
        temp = clamp(38 + active * 0.20 + rng.randn() * 3.5, 25, 100)
        on_ac = bool(rng.rand() < 0.6)
        battery = float(rng.randint(10, 101))
        min_lvl = int(rng.randint(1, 4))
        max_lvl = int(rng.randint(max(min_lvl + 1, 3), 6))
        perf_floor = int(rng.randint(2, 5))
        f = make_features(npu, package_w, temp, wall, cpu, on_ac, battery, min_lvl, max_lvl, gpu, video, cls)
        out = sess.run(["y_h"], {
            "features": f.reshape(1, 1, INPUT_DIM),
            "h_in": h,
        })
        h = out[0]
        x = np.concatenate([h.reshape(HIDDEN), f])
        y = heuristic_level(npu, package_w, temp, wall, cpu, on_ac, battery, min_lvl, max_lvl, perf_floor, prev_npu, gpu, video, cls)
        if i % 64 == 63:
            h = np.zeros_like(h)
        prev_npu = npu
        X.append(x)
        Y.append(y - 1)
    return np.array(X, dtype=np.float32), np.array(Y, dtype=np.int64)


def train(X, Y, epochs=700, lr=0.15):
    rng = np.random.RandomState(1)
    W = (rng.randn(5, LAST_IN_DIM) * 0.05).astype(np.float32)
    b = np.zeros(5, dtype=np.float32)
    n = len(X)
    for ep in range(epochs):
        idx = rng.permutation(n)
        total_loss = 0.0
        for s in range(0, n, 128):
            batch = idx[s:s + 128]
            xb, yb = X[batch], Y[batch]
            logits = xb @ W.T + b
            logits -= logits.max(axis=1, keepdims=True)
            p = np.exp(logits)
            p /= p.sum(axis=1, keepdims=True)
            loss = -np.log(p[np.arange(len(yb)), yb] + 1e-9).mean()
            total_loss += loss * len(yb)
            g = p
            g[np.arange(len(yb)), yb] -= 1.0
            g /= len(yb)
            W -= lr * (g.T @ xb + 1e-4 * W)
            b -= lr * g.sum(axis=0)
        if ep % 100 == 0:
            print(f"epoch {ep}: loss={total_loss / n:.4f}")
    return W, b


if __name__ == "__main__":
    if not os.path.exists(MODEL):
        m = build_model()
        os.makedirs(os.path.dirname(MODEL), exist_ok=True)
        import onnx
        onnx.save(m, MODEL)
    X, Y = build_dataset()
    W, b = train(X, Y)
    logits = X @ W.T + b
    acc = float((logits.argmax(axis=1) == Y).mean())
    print(f"train acc on heuristic targets: {acc:.3f}")
    data = {
        "version": 2,
        "input_dim": LAST_IN_DIM,
        "output_dim": 5,
        "weights": W.tolist(),
        "bias": b.tolist(),
    }
    with open(OUT_JSON, "w", encoding="utf-8") as fp:
        json.dump(data, fp, ensure_ascii=False, indent=2)
    print(f"saved {OUT_JSON}")
