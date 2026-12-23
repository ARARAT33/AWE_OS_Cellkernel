"""AWEOS system services.

Each service registers with the CELLKERNEL and exposes its API on the kernel's
IPC bus. Services own real host resources (filesystem, sockets, PTYs) on behalf
of applications, enforcing the kernel's capability boundaries.
"""
