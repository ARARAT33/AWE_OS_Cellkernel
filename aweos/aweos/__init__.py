"""AWEOS Host Runtime.

A genuinely functional, host-runnable implementation of the AWEOS operating
system built around the CELLKERNEL architecture. Every subsystem is wired to
real host capabilities (real filesystem, real processes, real hardware metrics,
real network sockets) through a single CELLKERNEL core so that the experience
is one coherent operating system, not a collection of demos.
"""

__version__ = "0.1.0"
__all__ = ["kernel", "services", "apps", "desktop", "i18n", "sdk"]
