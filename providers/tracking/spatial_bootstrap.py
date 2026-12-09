from pathlib import Path
import sys
def spatial_path():
    p=str(Path(__file__).resolve().parents[1]/'spatial')
    if p not in sys.path:sys.path.insert(0,p)
