#!/usr/bin/env python3
"""Summarize the unmodified rust-anything obligation checker output."""
import json
from pathlib import Path
import sys

value=json.loads(Path(sys.argv[1]).read_text())
def shape(item):
    if isinstance(item,dict):
        return {key:(len(value) if isinstance(value,list) else shape(value)) for key,value in item.items() if key not in ['obligations','entries','unexercised','candidates']}
    if isinstance(item,list):return len(item)
    return item
print(json.dumps(shape(value),indent=2))
