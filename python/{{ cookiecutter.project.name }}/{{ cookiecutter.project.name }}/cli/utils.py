"""Shared helpers for ``{{ cookiecutter.project.name }}`` CLI commands."""

from __future__ import annotations

import functools
import os
import sys
from collections.abc import Callable
from typing import Any, TextIO

import typer

__all__ = ['command']


def command(
    app: typer.Typer,
    name: str,
    **kwargs: Any,
) -> Callable:
    """Register a CLI command on ``app`` with error wrapping.

    A command error prints ``Error: <message>`` on stderr and exits 2,
    beside typer's own usage errors, so exit 1 is left to mean exactly
    the command's own nonzero outcome and a script gating on one can
    never read a failed run as the other. A write to stdout that fails
    in the command is a command error too, apart from a reader closing
    the pipe, which ends the run with 0.
    """

    def decorator(f: Callable, /) -> Callable:
        if private := name.startswith('_'):
            kwargs.setdefault('hidden', True)

        @functools.wraps(f)
        def wrapper(*args: Any, **kwargs: Any) -> Any:
            try:
                return f(*args, **kwargs)
            except (typer.Exit, typer.Abort, typer.BadParameter):
                raise
            except KeyboardInterrupt:
                typer.echo('Interrupted.', err=True)
                raise
            except BrokenPipeError:
                # a downstream reader closed the pipe (not an error):
                # point stdout at devnull so the interpreter's exit
                # flush stays quiet, and end the pipeline successfully
                _point_at_null_device(sys.stdout)
                raise SystemExit(0) from None
            except Exception as e:
                # a stdout that cannot take what it holds (a full device, a
                # descriptor not open for writing, a full non-blocking pipe)
                # fails again at the interpreter's exit flush, which reports
                # it after the error line and exits 120: point it at devnull;
                # a stdout closed at startup is None and one the command
                # closed is closed, both with nothing to flush
                if (sys.stdout is not None) and (not sys.stdout.closed):
                    try:
                        sys.stdout.flush()
                    except OSError:
                        _point_at_null_device(sys.stdout)
                error = type(e).__name__ if private else 'Error'
                typer.echo(f'{error}: {e}', err=True)
                raise SystemExit(2) from None

        return app.command(name, **kwargs)(wrapper)

    return decorator


# ------ helper functions


def _point_at_null_device(stream: TextIO) -> None:
    """Point the descriptor under ``stream`` at the null device.

    What the stream still holds then drains there, so neither a later
    write nor the interpreter's flush at exit fails on the same bytes.
    """
    devnull = os.open(os.devnull, os.O_WRONLY)
    descriptor = stream.fileno()
    os.dup2(devnull, descriptor)
    # os.open hands back the stream's own descriptor when that one was
    # closed under the stream: it then holds the null device and stays open
    if devnull != descriptor:
        os.close(devnull)
