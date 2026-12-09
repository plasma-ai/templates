"""Shared helpers for ``{{ cookiecutter.project.name }}`` CLI commands."""

from __future__ import annotations

import contextlib
import errno
import functools
import os
import sys
from collections.abc import Callable, Iterator
from typing import Any, TextIO

import typer

__all__ = ['command', 'guard_stderr']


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
    the pipe, which ends the run with 0. A reader closing stderr's pipe
    never stops a command: under :func:`guard_stderr`, the command runs
    to its end without stderr, and a public command's run then exits 0,
    as after a closed stdout.
    """

    def decorator(f: Callable, /) -> Callable:
        if private := name.startswith('_'):
            kwargs.setdefault('hidden', True)

        @functools.wraps(f)
        def wrapper(*args: Any, **kwargs: Any) -> Any:
            try:
                with _run_past_closed_stderr(private=private):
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


def guard_stderr() -> None:
    """Point ``sys.stderr`` at a stream that a lost reader never stops.

    A descriptor closed at startup takes the null device, where click
    would print a usage error on stdout. A write to a descriptor not open
    for writing is dropped, as one to a closed descriptor is. A write that
    meets a pipe whose reader has gone is dropped too, and raises
    ``BrokenPipeError``, as the pipe would, except in a command's body,
    which runs on to its end (see :func:`command`). Either way the stream
    turns to the null device, so neither its later writes nor the
    interpreter's flush at exit fail on the same bytes again.
    """
    stream = sys.stderr
    if stream is None:
        # the lowest free descriptor: 2 itself, unless stdin or stdout was
        # closed too, so no file the run opens later takes stderr's place;
        # held open for the whole run, as stderr is
        stream = open(os.devnull, 'w', encoding='utf-8')  # noqa: SIM115
    sys.stderr = _Stderr(stream)


# ------ helper classes


class _Stderr:
    """The run's stderr, which drops a write its descriptor cannot take.

    Every other attribute is the wrapped stream's, save its ``buffer``,
    which would let a writer past the guard (see :func:`guard_stderr`).
    """

    def __init__(self: _Stderr, stream: TextIO) -> None:
        """Initialize the stream around ``stream``."""
        self._stream = stream
        #: whether a write met a pipe whose reader had gone
        self.closed_pipe = False
        #: whether such a write returns as if made, as a command's body needs
        self.carry_on = False

    def write(self: _Stderr, text: str) -> int:
        """Write ``text``, or drop it where the descriptor cannot take it."""
        # a pipe stays closed once its reader has gone: a later line fails as
        # the first did, though the null device took the stream's place
        if self.closed_pipe and (not self.carry_on):
            raise BrokenPipeError(errno.EPIPE, os.strerror(errno.EPIPE))
        self._guard(self._stream.write, text)
        return len(text)

    def flush(self: _Stderr) -> None:
        """Flush the stream, or drop what it holds where it cannot."""
        self._guard(self._stream.flush)

    def __getattr__(self: _Stderr, name: str) -> Any:
        """Return the wrapped stream's attribute ``name``."""
        # click writes to the buffer of a stream it holds misconfigured (an
        # ASCII encoding); with none, it writes to the stream
        if name == 'buffer':
            raise AttributeError(name)
        return getattr(self._stream, name)

    def _guard(self: _Stderr, call: Callable[..., Any], *args: Any) -> None:
        """Run ``call`` on the stream, past a descriptor that takes no write."""
        try:
            call(*args)
        except OSError as e:
            if e.errno not in (errno.EPIPE, errno.EBADF):
                raise
            # the bytes the stream still holds drain into the null device
            _point_at_null_device(self._stream)
            if e.errno == errno.EPIPE:
                self.closed_pipe = True
                if not self.carry_on:
                    raise


# ------ helper functions


@contextlib.contextmanager
def _run_past_closed_stderr(*, private: bool) -> Iterator[None]:
    """Run a command's body on past a stderr whose reader has gone.

    The body's lines to such a stderr are dropped. A public command's
    run then exits 0 however the body ended, as after a closed stdout,
    save an interrupt, whose line meets the closed pipe and exits 1, as
    typer exits on one. A private command keeps the body's outcome, the
    exit code its caller reads.
    """
    stderr = sys.stderr
    if not isinstance(stderr, _Stderr):
        yield
        return
    stderr.carry_on = True
    try:
        yield
    except KeyboardInterrupt:
        raise
    except BaseException:
        if private or (not stderr.closed_pipe):
            raise
    finally:
        stderr.carry_on = False
    if (not private) and stderr.closed_pipe:
        # the body's own failed write to stdout is dropped above, and the text
        # stdout still holds fails again at the interpreter's exit flush,
        # which exits 120: point it at devnull, as the wrapper does; a stdout
        # that is None or closed holds nothing to flush
        if (sys.stdout is not None) and (not sys.stdout.closed):
            try:
                sys.stdout.flush()
            except OSError:
                _point_at_null_device(sys.stdout)
        raise SystemExit(0)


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
