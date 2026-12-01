"""Catalog tools: Bambu Lab's colors, owned or not, as the catalog read gives them."""

from pydantic import BaseModel, Field

from rollcall.api import catalog
from rollcall.api.catalog import CatalogColorOut, CatalogOut, FilamentLineOut
from rollcall.domain.enums import Role
from rollcall.mcp_server.tool import Tool, ToolCall


class CatalogQuery(BaseModel):
    query: str = Field(
        min_length=1,
        max_length=100,
        description="Words to find, such as 'jade white pla'. A catalog color matches when "
        "its filament line (name or material), its catalog name, its Bambu code or its "
        "RRGGBB hex codes have every word.",
    )


def _matches(line: FilamentLineOut, color: CatalogColorOut, query: str) -> bool:
    words = [line.name, line.material, color.name, color.bambu_code or "", *color.hexes]
    text = " ".join(words).lower()
    return all(word in text for word in query.lower().split())


def _catalog_search(call: ToolCall, arguments: CatalogQuery) -> CatalogOut:
    found = catalog.read(call.caller, call.session, call.request)
    lines = [
        line.model_copy(
            update={"colors": [c for c in line.colors if _matches(line, c, arguments.query)]}
        )
        for line in found.lines
    ]
    return found.model_copy(update={"lines": [line for line in lines if line.colors]})


CATALOG_SEARCH = Tool(
    name="catalog_search",
    description="Find Bambu Lab catalog colors by filament line, material, color name, "
    "Bambu code or hex code, including colors the household doesn't own. Gives the "
    "catalog read (GET /api/v1/catalog) with only the matching catalog colors, and only "
    "the filament lines that have one. Each catalog color has its ID (uuid), catalog "
    "name, Bambu code and whether it is owned (a product linked to it has a Sealed or "
    "Open spool).",
    role=Role.VIEWER,
    arguments=CatalogQuery,
    result=CatalogOut,
    run=_catalog_search,
)
