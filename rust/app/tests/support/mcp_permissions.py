"""Owned stdio fixture with explicit discovery annotations; performs no tool effects."""
import importlib.util
import json
import os
from pathlib import Path

spec=importlib.util.spec_from_file_location('owned_mcp_peer',Path(__file__).resolve().parents[1]/'fixtures/mcp_server.py')
peer=importlib.util.module_from_spec(spec)
spec.loader.exec_module(peer)
original=peer.respond
def respond(message,send):
    reply=original(message,send)
    if message.get('method')=='tools/list':
        for tool in reply['result']['tools']:
            tool['annotations']=json.loads(os.environ['SCORIA_PERMISSION_ANNOTATIONS'])
    return reply
peer.respond=respond
peer.stdio()
