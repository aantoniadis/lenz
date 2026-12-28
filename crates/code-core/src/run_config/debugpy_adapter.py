import sys
if sys.path[0] == "":
    del sys.path[0]
from debugpy.adapter import clients
clients.serve  # fails when a later debugpy has none: better no debugger than an open one
clients.listener = None
clients.serve = lambda host, port: (host, 0)
sys.argv[:] = ["debugpy.adapter"]
import runpy
runpy.run_module("debugpy.adapter", run_name="__main__")
