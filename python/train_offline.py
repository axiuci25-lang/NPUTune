"""离线预训练 NPUTune 的最后一层线性策略头（20 -> 5），导出 JSON 供 Rust 内嵌为初始权重。

思路：用与 Rust 侧一致的启发式规则生成合成状态样本，经 ONNX LSTM 骨干得到隐特征，
再拼接 4 维状态特征，训练一个 softmax 线性层去拟合启发式目标档位。
运行时 Rust 会继续用真实/模拟数据在线微调这一层。
"""
import json
import os
import numpy as np
import onnxruntime as ort

from make_model import build_model, INPUT_DIM, HIDDEN

HERE = os.path.dirname(os.path.abspath(__file__))
MODEL = os.path.join(HERE, "..", "rust", "crates", "nputune-core", "assets", "nputune_lstm_h16.onnx")
OUT_JSON = os.path.join(HERE, "..", "rust", "crates", "nputune-core", "assets", "last_layer_init.json")


def clamp(v, lo, hi):
    return max(lo, min(hi, v))


def load_type(util):
    if util < 5:
        return 0
    if util < 25:
        return 1
    if util < 60:
        return 2
    return 3


def make_features(util, package_w, temp, wall, cpu, on_ac, battery, min_lvl, max_lvl):
    f = np.zeros(INPUT_DIM, dtype=np.float32)
    f[0] = clamp(util, 0, 100) / 100.0
    f[1] = clamp(package_w, 0, 45) / 30.0
    f[2] = clamp((temp - 30.0) / 60.0, 0, 1)
    f[3] = clamp((temp - wall) / 20.0, -1, 1)
    f[4] = clamp(cpu, 0, 100) / 100.0
    f[5] = 1.0 if on_ac else 0.0
    f[6] = clamp(battery, 0, 100) / 100.0
    f[7] = (min_lvl - 1) / 4.0
    f[8] = (max_lvl - 1) / 4.0
    f[9] = load_type(util) / 3.0
    return f


def heuristic_level(util, package_w, temp, wall, cpu, on_ac, battery, min_lvl, max_lvl, perf_floor, prev_util):
    """与 Rust controller::heuristic_level 保持一致的规则。"""
    delta = util - prev_util
    if util < 5.0 and delta < 10.0:
        lvl = float(min_lvl)
    else:
        load_score = (clamp(util, 0, 100) / 100.0) * 0.75 + (clamp(cpu, 0, 100) / 100.0) * 0.25
        lvl = 1.0 + load_score * 4.0
        if delta > 25.0:
            lvl += 1.0
        if util >= 30.0:
            lvl = max(lvl, float(perf_floor))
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


def extra4(f):
    return np.array([f[0], f[1], f[2], f[4]], dtype=np.float32)


def build_dataset(n=4000, seed=7):
    rng = np.random.RandomState(seed)
    sess = ort.InferenceSession(MODEL, providers=["CPUExecutionProvider"])
    X, Y = [], []
    h = np.zeros((1, 1, HIDDEN), dtype=np.float32)
    c = np.zeros((1, 1, HIDDEN), dtype=np.float32)
    prev_util = 0.0
    for i in range(n):
        # 模拟具有时间相关性的负载序列
        base = rng.choice([0, 8, 30, 55, 80, 97], p=[0.2, 0.15, 0.15, 0.2, 0.18, 0.12])
        util = float(clamp(base + rng.randn() * 8, 0, 100))
        package_w = float(clamp(4 + util * 0.18 + rng.randn() * 1.5, 1, 40))
        wall = float(rng.choice([75, 80, 85, 90]))
        temp = float(clamp(38 + util * 0.28 + rng.randn() * 4, 25, 100))
        cpu = float(clamp(10 + util * 0.3 + rng.randn() * 10, 0, 100))
        on_ac = bool(rng.rand() < 0.6)
        battery = float(rng.randint(10, 101))
        min_lvl = int(rng.randint(1, 4))
        max_lvl = int(rng.randint(max(min_lvl + 1, 3), 6))
        perf_floor = int(rng.randint(2, 5))
        if rng.random() < 0.3:
            util = float(clamp(prev_util + rng.randn() * 5, 0, 100))  # 平滑过渡
        f = make_features(util, package_w, temp, wall, cpu, on_ac, battery, min_lvl, max_lvl)
        out = sess.run(["y_h", "y_c"], {
            "features": f.reshape(1, 1, INPUT_DIM),
            "h_in": h,
            "c_in": c,
        })
        h, c = out[0], out[1]
        x = np.concatenate([h.reshape(HIDDEN), extra4(f)])
        y = heuristic_level(util, package_w, temp, wall, cpu, on_ac, battery, min_lvl, max_lvl, perf_floor, prev_util)
        # 平滑步进时重置隐状态，避免长序列漂移
        if i % 64 == 63:
            h = np.zeros_like(h)
            c = np.zeros_like(c)
        prev_util = util
        X.append(x)
        Y.append(y - 1)
    return np.array(X, dtype=np.float32), np.array(Y, dtype=np.int64)


def train(X, Y, epochs=600, lr=0.15):
    rng = np.random.RandomState(1)
    W = (rng.randn(5, 20) * 0.05).astype(np.float32)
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
        "version": 1,
        "input_dim": 20,
        "output_dim": 5,
        "weights": W.tolist(),
        "bias": b.tolist(),
    }
    with open(OUT_JSON, "w", encoding="utf-8") as fp:
        json.dump(data, fp, ensure_ascii=False, indent=2)
    print(f"saved {OUT_JSON}")
