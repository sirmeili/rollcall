"""Product names: the default name and the catalog name (see GLOSSARY.md).

The AMS and making a product from a catalog color name products here.

The Rust front door has the same in `server-rs/src/products/names.rs`, which also gives a product
that gains a catalog link its catalog name. A change to one is made in both.
"""

# Product.display_name is a String(100).
NAME_LENGTH = 100


def default_name(kind: str, color_rgba: str) -> str:
    """A product's name when first seen on a tag or in the AMS: its material, then ` #` and
    the first six hex digits of its color, such as PLA Basic #FF0000."""
    return f"{kind} #{color_rgba[:6]}"


def catalog_name(color_name: str, line_name: str) -> str:
    """A catalog color's name, a space, then its filament line's name, such as Hot Pink PLA
    Basic, cut to fit a product's name."""
    return f"{color_name} {line_name}"[:NAME_LENGTH]
