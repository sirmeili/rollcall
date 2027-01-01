//! Reading OFDB's export: every brand, filament, variant, size, store and purchase link that it
//! knows. Only Bambu Lab's are kept.
//!
//! The records name each other by `id`, which OFDB makes from names and can change. Each also has
//! a `uuid` that stays, so the catalog uses that.
//!
//! Every field that the catalog needs is checked, as Python's Pydantic did it. What is wrong is a
//! short sentence that an Admin sees, and then the catalog stays as it was.

use std::collections::{HashMap, HashSet};
use std::io::{ErrorKind, Read};

use flate2::read::GzDecoder;
use serde_json::{Value, json};

use crate::fields::{Mistake, any_text, flag, text};
use crate::json::{self, Json};
use crate::values::{not_like, number};

const BAMBU_LAB: &str = "bambu_lab";
/// The export is about 14 MB today. This leaves room to grow, and stops a file that is made to
/// become enormous.
const MOST_BYTES: u64 = 256 * 1024 * 1024;
const LONGEST_REASON: usize = 200;

/// Bambu Lab's part of the export, in its order.
pub struct Export {
    pub version: String,
    pub brand: Brand,
    pub filaments: Vec<Filament>,
    pub variants: Vec<Variant>,
    pub sizes: Vec<Size>,
}

/// What every record has.
pub struct Record {
    pub uuid: String,
    id: String,
    /// The UUIDs of the records that OFDB merged into this one.
    pub moved_from: Vec<String>,
}

pub struct Brand {
    pub record: Record,
    pub name: String,
}

/// A filament line, such as PLA Basic.
pub struct Filament {
    pub record: Record,
    pub name: String,
    pub material: String,
    pub density: Option<f64>,
    pub min_print_temperature: Option<i64>,
    pub max_print_temperature: Option<i64>,
    pub min_bed_temperature: Option<i64>,
    pub max_bed_temperature: Option<i64>,
}

/// A color of a filament line.
pub struct Variant {
    pub record: Record,
    /// The UUID of its filament line.
    pub filament: String,
    pub name: String,
    /// RRGGBB.
    pub hex: String,
    /// Of a filament with several colors, the others.
    pub extra_hexes: Vec<String>,
    /// Its colors blend into each other.
    pub gradient: bool,
    pub discontinued: bool,
}

/// A size in which a color is sold.
pub struct Size {
    pub record: Record,
    /// The UUID of its color.
    pub variant: String,
    pub weight: f64,
    pub refill: bool,
    /// The code that Bambu Lab sells it under.
    pub article_number: Option<String>,
    pub discontinued: bool,
    /// The JSON to store: `[{"store": "...", "url": "..."}]`.
    pub purchase_links: Value,
}

pub fn read_export(file: &[u8]) -> Result<Export, String> {
    let export = json::parse(&unpack(file)?).map_err(|_| "export is not valid JSON")?;
    let Json::Object(mut export) = export else {
        return Err("export is not a JSON object".to_owned());
    };
    let version = take(&mut export, "version").and_then(|version| text(1, 64)(version).ok());
    let version = version.ok_or("export has no version")?;
    let mut table = |name: &'static str| {
        let records = match take(&mut export, name) {
            Some(Json::List(records)) => records.into_iter().map(Fields::of).collect(),
            _ => None,
        };
        let records: Option<Vec<Fields>> = records;
        let records = records.ok_or_else(|| format!("export has no {name} list"))?;
        Ok::<_, String>(Table { name, records })
    };
    let brands = table("brands")?;
    let filaments = table("filaments")?;
    let variants = table("variants")?;
    let sizes = table("sizes")?;
    let stores = table("stores")?;
    let links = table("purchase_links")?;

    let brands = brands.with("slug", |slug| (slug == BAMBU_LAB).then_some(()));
    let mut brands = brands.into_iter();
    let (Some((mut brand, ())), None) = (brands.next(), brands.next()) else {
        return Err("export has no Bambu Lab brand".to_owned());
    };
    let brand = Brand {
        record: brand.record()?,
        name: brand.required("name", text(1, 200))?,
    };

    let of_brand = |id: &str| (id == brand.record.id).then_some(());
    let filaments: Vec<Filament> = filaments
        .with("brand_id", of_brand)
        .into_iter()
        .map(|(fields, ())| read_filament(fields))
        .collect::<Result<_, _>>()?;
    if filaments.is_empty() {
        return Err("export has no Bambu Lab filament lines".to_owned());
    }
    let by_id = uuids(filaments.iter().map(|it| &it.record));
    let variants: Vec<Variant> = variants
        .with("filament_id", |id| by_id.get(id).cloned())
        .into_iter()
        .map(|(fields, filament)| read_variant(fields, filament))
        .collect::<Result<_, _>>()?;
    let by_id = uuids(variants.iter().map(|it| &it.record));
    let mut sizes: Vec<Size> = sizes
        .with("variant_id", |id| by_id.get(id).cloned())
        .into_iter()
        .map(|(fields, variant)| read_size(fields, variant))
        .collect::<Result<_, _>>()?;
    add_purchase_links(&mut sizes, links, &store_names(stores))?;

    check_unique("filaments", filaments.iter().map(|it| &it.record))?;
    check_unique("variants", variants.iter().map(|it| &it.record))?;
    check_unique("sizes", sizes.iter().map(|it| &it.record))?;
    Ok(Export {
        version,
        brand,
        filaments,
        variants,
        sizes,
    })
}

fn unpack(file: &[u8]) -> Result<Vec<u8>, String> {
    let mut unpacked = Vec::new();
    // One byte more, to notice that there is more.
    let mut decoder = GzDecoder::new(file).take(MOST_BYTES + 1);
    let read = decoder.read_to_end(&mut unpacked);
    if unpacked.len() as u64 > MOST_BYTES {
        return Err("export too large".to_owned());
    }
    match read {
        Ok(_) => Ok(unpacked),
        Err(error) if error.kind() == ErrorKind::UnexpectedEof => {
            Err("download incomplete".to_owned())
        }
        Err(_) => Err("download is not a valid gzip file".to_owned()),
    }
}

// --- The records -------------------------------------------------------------------------------

fn read_filament(mut fields: Fields) -> Result<Filament, String> {
    Ok(Filament {
        record: fields.record()?,
        name: fields.required("name", text(1, 200))?,
        material: fields.required("material", text(1, 64))?,
        density: fields.optional("density", decimal)?,
        min_print_temperature: fields.optional("min_print_temperature", number)?,
        max_print_temperature: fields.optional("max_print_temperature", number)?,
        min_bed_temperature: fields.optional("min_bed_temperature", number)?,
        max_bed_temperature: fields.optional("max_bed_temperature", number)?,
    })
}

fn read_variant(mut fields: Fields, filament: String) -> Result<Variant, String> {
    let record = fields.record()?;
    let name = fields.required("name", text(1, 200))?;
    let main = fields.required("color_hex", hex)?;
    let mut hexes = fields.list("color_hexes", hex)?;
    let discontinued = fields.required("discontinued", flag)?;
    let traits = fields.optional("traits", object)?;
    // The first of several colors is also the main one.
    if hexes.first() == Some(&main) {
        hexes.remove(0);
    }
    let gradual = take(&mut traits.unwrap_or_default(), "gradual_color_change");
    Ok(Variant {
        record,
        filament,
        name,
        hex: main,
        extra_hexes: hexes,
        gradient: gradual == Some(Json::Flag(true)),
        discontinued,
    })
}

fn read_size(mut fields: Fields, variant: String) -> Result<Size, String> {
    Ok(Size {
        record: fields.record()?,
        variant,
        weight: fields.required("filament_weight", decimal)?,
        refill: match fields.take("spool_refill") {
            Some(value) => fields.checked("spool_refill", value, flag)?,
            None => false,
        },
        article_number: fields.optional("article_number", text(0, 64))?,
        discontinued: fields.required("discontinued", flag)?,
        purchase_links: json!([]),
    })
}

/// The stores' names by their IDs. One without an ID is that of the links that name no store.
fn store_names(stores: Table) -> HashMap<Option<String>, Option<String>> {
    let names = stores.records.into_iter().filter_map(|mut store| {
        let id = match store.take("id") {
            None | Some(Json::Null) => None,
            Some(id) => Some(any_text(id).ok()?),
        };
        let name = store.take("name").and_then(|name| any_text(name).ok());
        Some((id, name))
    });
    names.collect()
}

fn add_purchase_links(
    sizes: &mut [Size],
    links: Table,
    stores: &HashMap<Option<String>, Option<String>>,
) -> Result<(), String> {
    let ids: HashSet<String> = sizes.iter().map(|size| size.record.id.clone()).collect();
    let mut by_size: HashMap<String, Vec<Value>> = HashMap::new();
    for (mut link, size) in links.with("size_id", |id| ids.get(id).cloned()) {
        let url = link.required("url", text(1, 2000))?;
        let store = link.optional("store_id", any_text)?;
        let store = stores.get(&store).cloned().flatten();
        let links = by_size.entry(size).or_default();
        links.push(json!({"store": store, "url": url}));
    }
    for size in sizes {
        if let Some(links) = by_size.remove(&size.record.id) {
            size.purchase_links = links.into();
        }
    }
    Ok(())
}

/// The records' UUIDs by their IDs.
fn uuids<'a>(records: impl Iterator<Item = &'a Record>) -> HashMap<String, String> {
    records
        .map(|record| (record.id.clone(), record.uuid.clone()))
        .collect()
}

/// The records name each other by ID, so with one that is there twice, some would get the wrong
/// one's.
fn check_unique<'a>(
    table: &str,
    records: impl Iterator<Item = &'a Record> + Clone,
) -> Result<(), String> {
    let (mut uuids, mut ids) = (HashSet::new(), HashSet::new());
    if !records.clone().all(|record| uuids.insert(&record.uuid)) {
        return Err(format!("export repeats a UUID in {table}"));
    }
    if !records.clone().all(|record| ids.insert(&record.id)) {
        return Err(format!("export repeats an id in {table}"));
    }
    Ok(())
}

// --- Their fields ------------------------------------------------------------------------------

/// One of the export's lists.
struct Table {
    name: &'static str,
    records: Vec<Fields>,
}

impl Table {
    /// The records for which `wanted` gives something, asked with the text in one of their
    /// fields. Only these are checked.
    fn with<T>(self, field: &str, wanted: impl Fn(&str) -> Option<T>) -> Vec<(Fields, T)> {
        let records = self.records.into_iter().filter_map(|mut record| {
            let found = match record.get(field) {
                Some(Json::Text(text)) => wanted(text),
                _ => None,
            }?;
            record.table = self.name;
            Some((record, found))
        });
        records.collect()
    }
}

/// A record whose fields are taken out one by one. The first mistake counts, so ask for them in
/// the order in which they were always checked.
struct Fields {
    /// For what is said about a mistake.
    table: &'static str,
    left: Vec<(String, Json)>,
}

impl Fields {
    fn of(value: Json) -> Option<Self> {
        let left = object(value).ok()?;
        Some(Self { table: "", left })
    }

    fn get(&self, name: &str) -> Option<&Json> {
        let mut fields = self.left.iter();
        fields
            .find(|(known, _)| known == name)
            .map(|(_, value)| value)
    }

    fn take(&mut self, name: &str) -> Option<Json> {
        take(&mut self.left, name)
    }

    fn record(&mut self) -> Result<Record, String> {
        Ok(Record {
            uuid: self.required("uuid", text(1, 36))?,
            id: self.required("id", any_text)?,
            moved_from: self.list("moved_from", |uuid| text(1, 36)(uuid))?,
        })
    }

    fn required<T>(
        &mut self,
        name: &str,
        read: impl FnOnce(Json) -> Result<T, Mistake>,
    ) -> Result<T, String> {
        match self.take(name) {
            Some(value) => self.checked(name, value, read),
            None => Err(self.problem("missing", name)),
        }
    }

    /// One that may be left out or null.
    fn optional<T>(
        &mut self,
        name: &str,
        read: impl FnOnce(Json) -> Result<T, Mistake>,
    ) -> Result<Option<T>, String> {
        match self.take(name) {
            None | Some(Json::Null) => Ok(None),
            Some(value) => self.checked(name, value, read).map(Some),
        }
    }

    /// A list that may be left out or null, and then is empty.
    fn list<T>(
        &mut self,
        name: &str,
        read: impl Fn(Json) -> Result<T, Mistake>,
    ) -> Result<Vec<T>, String> {
        let items = match self.take(name) {
            None | Some(Json::Null) => return Ok(Vec::new()),
            Some(Json::List(items)) => items,
            Some(_) => return Err(self.problem("not valid", name)),
        };
        let items = items.into_iter().enumerate();
        items
            .map(|(number, item)| self.checked(&format!("{name}.{number}"), item, &read))
            .collect()
    }

    fn checked<T>(
        &self,
        name: &str,
        value: Json,
        read: impl FnOnce(Json) -> Result<T, Mistake>,
    ) -> Result<T, String> {
        read(value).map_err(|_| self.problem("not valid", name))
    }

    fn problem(&self, what: &str, field: &str) -> String {
        let reason = format!("export has a {what} field: {}.{field}", self.table);
        reason.chars().take(LONGEST_REASON).collect()
    }
}

fn take(fields: &mut Vec<(String, Json)>, name: &str) -> Option<Json> {
    let at = fields.iter().position(|(known, _)| known == name)?;
    Some(fields.swap_remove(at).1)
}

fn object(value: Json) -> Result<Vec<(String, Json)>, Mistake> {
    match value {
        Json::Object(fields) => Ok(fields),
        _ => Err(("dict_type", "Input should be a valid dictionary".to_owned())),
    }
}

/// The color `#rrggbb`, as RRGGBB.
fn hex(value: Json) -> Result<String, Mistake> {
    let hex = any_text(value)?;
    match hex.strip_prefix('#') {
        Some(digits) if digits.len() == 6 && digits.bytes().all(|d| d.is_ascii_hexdigit()) => {
            Ok(digits.to_uppercase())
        }
        _ => Err(not_like("^#[0-9A-Fa-f]{6}$")),
    }
}

/// A number, also as a text (`"1.24"`) or as yes or no.
fn decimal(value: Json) -> Result<f64, Mistake> {
    let not_valid = || {
        let message = "Input should be a valid number".to_owned();
        ("float_type", message)
    };
    match value {
        Json::Flag(flag) => Ok(f64::from(u8::from(flag))),
        Json::Number(number) | Json::Text(number) => number.trim().parse().map_err(|_| not_valid()),
        _ => Err(not_valid()),
    }
}
