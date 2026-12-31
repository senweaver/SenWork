"""Error types for the SenWeaverCoding Python SDK."""

from __future__ import annotations

from typing import Any, Optional


class RpcError(Exception):
    """Base exception for all RPC errors."""

    def __init__(self, message: str, code: Optional[int] = None, data: Any = None):
        super().__init__(message)
        self.code = code
        self.data = data


class ParseError(RpcError):
    """The server could not parse the JSON-RPC request (-32700)."""


class InvalidRequest(RpcError):
    """The JSON-RPC request envelope is invalid (-32600)."""


class MethodNotFound(RpcError):
    """The requested RPC method does not exist (-32601)."""


class InvalidParams(RpcError):
    """Invalid parameters were provided to the RPC method (-32602)."""


class InternalError(RpcError):
    """Internal error in the SenWeaverCoding runtime (-32603)."""


class SessionNotFound(RpcError):
    """Session does not exist or has expired (-32000)."""


class SessionLimitReached(RpcError):
    """The server refused to create another session (-32001)."""


class SessionTimeout(RpcError):
    """The session turn timed out (-32002)."""


class AgentError(RpcError):
    """The agent turn failed (-32003)."""


class ToolError(RpcError):
    """Tool execution failed or the tool is unavailable (-32004)."""


# Backwards-compatible alias: earlier SDK releases exposed ToolNotFound.
ToolNotFound = ToolError


class MemoryStoreError(RpcError):
    """Memory store/recall failed (-32005)."""


class BlackboardError(RpcError):
    """Blackboard operation failed (-32006)."""


class AuthError(RpcError):
    """The transport rejected the request for missing/invalid credentials (-32007)."""


class TransportError(RpcError):
    """Failed to connect or communicate over the transport."""


# Map JSON-RPC error codes to Python exception types. Mirrors
# src/rpc/codec.rs in the SenWeaverCoding server.
_ERROR_CODE_MAP = {
    -32700: ParseError,
    -32600: InvalidRequest,
    -32601: MethodNotFound,
    -32602: InvalidParams,
    -32603: InternalError,
    -32000: SessionNotFound,
    -32001: SessionLimitReached,
    -32002: SessionTimeout,
    -32003: AgentError,
    -32004: ToolError,
    -32005: MemoryStoreError,
    -32006: BlackboardError,
    -32007: AuthError,
}


def from_code(code: int, message: str, data: Any = None) -> RpcError:
    """Construct the appropriate exception type from a JSON-RPC error code."""
    cls = _ERROR_CODE_MAP.get(code, RpcError)
    return cls(message, code=code, data=data)
