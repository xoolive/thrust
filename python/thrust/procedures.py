"""The SIDs and STARs of every source, with their legs and the attributes
of the legs (path terminator, altitude and speed constraints, course, turn
direction…) when the source publishes them.

``resolve_procedure()`` returns all the procedures of a query (designator,
kind, airport, runway, transition), with the same rules for every source
and in the WebAssembly binding: the caller decides what an ambiguous query
means.
"""

from .core.procedures import (
    AiploaderProceduresSource,
    AixmProceduresSource,
    CifpProceduresSource,
    Constraint,
    DdrProceduresSource,
    NasrProceduresSource,
    ProcedureLeg,
    ProcedureRecord,
)

__all__ = [
    "AiploaderProceduresSource",
    "AixmProceduresSource",
    "CifpProceduresSource",
    "Constraint",
    "DdrProceduresSource",
    "NasrProceduresSource",
    "ProcedureLeg",
    "ProcedureRecord",
]
