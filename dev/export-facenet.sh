#!/usr/bin/env bash
set -euo pipefail
OUT="$(realpath "${1:-${XDG_DATA_HOME:-$HOME/.local/share}/numa/models}")"
WORK="${WORK:-$(mktemp -d)}"
cd "$WORK"
python3 -m venv venv
PIP_NO_CACHE_DIR=1 venv/bin/pip install -q torch --index-url https://download.pytorch.org/whl/cpu
PIP_NO_CACHE_DIR=1 venv/bin/pip install -q onnx onnxruntime requests
curl -fsSL -o inception_resnet_v1.py https://raw.githubusercontent.com/timesler/facenet-pytorch/v2.5.3/models/inception_resnet_v1.py
curl -fsSL -o vggface2.pt https://github.com/timesler/facenet-pytorch/releases/download/v2.2.9/20180402-114759-vggface2.pt
sed -i 's/^from \.utils\.download import download_url_to_file/download_url_to_file = None/' inception_resnet_v1.py
venv/bin/python - "$OUT" <<'PY'
import sys, torch, numpy as np, onnxruntime
sys.path.insert(0, '.')
from inception_resnet_v1 import InceptionResnetV1
model = InceptionResnetV1(pretrained=None, classify=False)
weights = torch.load('vggface2.pt', map_location='cpu', weights_only=True)
weights = {k: v for k, v in weights.items() if not k.startswith('logits.')}
model.load_state_dict(weights)
model.eval()
out = f"{sys.argv[1]}/facenet_vggface2.onnx"
torch.onnx.export(model, torch.zeros(1, 3, 160, 160), out,
                  input_names=['face'], output_names=['embedding'],
                  dynamic_axes={'face': {0: 'n'}, 'embedding': {0: 'n'}},
                  opset_version=17, dynamo=False)
x = torch.rand(2, 3, 160, 160) * 2 - 1
want = model(x).detach().numpy()
got = onnxruntime.InferenceSession(out).run(None, {'face': x.numpy()})[0]
print('largest difference from PyTorch:', float(np.abs(want - got).max()))
PY
sha256sum "$OUT/facenet_vggface2.onnx"
stat -c '%s bytes' "$OUT/facenet_vggface2.onnx"
