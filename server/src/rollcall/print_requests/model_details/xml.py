"""XML read through defusedxml: entities, DTDs and external references are refused, so a
hostile file can't expand itself or reach outside the zip."""

from collections.abc import Iterator
from xml.etree.ElementTree import Element, ParseError

from defusedxml import DefusedXmlException
from defusedxml.ElementTree import fromstring, iterparse

from rollcall.print_requests.model_details.entries import Entry, Unreadable

_REFUSED = (ParseError, DefusedXmlException)


def parse(name: str, content: bytes) -> Element:
    """A small entry's root element; Unreadable when it isn't safe, well-formed XML."""
    try:
        return fromstring(content, forbid_dtd=True)
    except _REFUSED as error:
        raise Unreadable(name) from error


def metadata(element: Element) -> dict[str | None, str | None]:
    """The element's `<metadata key=... value=...>` children, by key."""
    return {m.get("key"): m.get("value") for m in element.iterfind("metadata")}


def local(element: Element) -> str:
    """The element's name without its namespace."""
    return element.tag.rpartition("}")[2]


def stream(name: str, source: Entry) -> Iterator[tuple[str, Element]]:
    """("start" or "end", element) for each element as it is read. Each element is dropped
    from its parent once it ends, so a large mesh is never kept; read what you need at its
    "end". Unreadable when it isn't safe, well-formed XML."""
    open_elements: list[Element] = []
    try:
        for event, element in iterparse(source, events=("start", "end"), forbid_dtd=True):
            if event == "start":
                open_elements.append(element)
                yield event, element
                continue
            yield event, element
            open_elements.pop()
            if open_elements and len(open_elements[-1]) and open_elements[-1][-1] is element:
                del open_elements[-1][-1]
    except _REFUSED as error:
        raise Unreadable(name) from error
