// Port of KiCad 10.0.8 eeschema/dialogs/dialog_symbol_properties.cpp (OnAddField, OnDeleteField, TransferDataFromWindow for new and deleted fields), with OnAddField, OnDeleteField, OnMoveUp and OnMoveDown of eeschema/dialogs/dialog_sheet_properties.cpp and eeschema/dialogs/dialog_label_properties.cpp (WX_GRID::OnMoveRowUp and OnMoveRowDown of common/widgets/wx_grid.cpp).

use crate::kiid::Kiid;
use crate::sch::field::{Field, FieldId, FieldParent, GLOBALLABEL_MANDATORY_FIELDS, MANDATORY_FIELDS, SHEET_MANDATORY_FIELDS, field_names_are_duplicates, field_names_are_duplicates_in, is_netclass_label_field_name};
use crate::sch::label::{Label, LabelKind};
use crate::sch::screen::SchItem;
use crate::sch::sheet::Sheet;
use crate::sch::symbol::Symbol;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::sch_fields::new_field;
use super::CommandError;

pub(super) const SYMBOL_FIELD_ADD: CommandDef = CommandDef {
    name: "symbol.field_add",
    effects: &[],
    title: "Add a field to one symbol, sheet or label",
    description: "Adds a user field to one symbol, as the Add Field button of KiCad's Symbol Properties dialog does: \
                  the field is hidden, empty, at the position of the symbol, at the angle of the reference. Without \
                  a name it is named Field followed by the number of rows of the dialog: the fields of the symbol and \
                  the template fields that it lacks. A name that a field has already is refused with KiCad's message. \
                  As in KiCad, a default name that a field has already adds a second row of that name, and the later \
                  row replaces the earlier field when the dialog is accepted: the new empty field replaces it. A sheet \
                  gets a hidden field at the angle of its Sheetname field, named Field followed by its number of \
                  fields (Sheet Properties). A label gets a field with the attributes of its last field, named Net \
                  Class while it has no other fields than the sheet references and a net class, and Field after that \
                  (Label Properties).",
    args: &[
        ArgDef::new("id", ArgKind::Id, "The symbol, sheet or label.").required(),
        ArgDef::new("name", ArgKind::Text, "Name for this new user field, e.g. \"MPN\"; a name already present is refused. Omitted: an automatic name (Field<n> on a symbol or sheet; Net Class or Field on a label)."),
    ],
    kicad_actions: &[],
    run: symbol_field_add,
};

pub(super) const SYMBOL_FIELD_DELETE: CommandDef = CommandDef {
    name: "symbol.field_delete",
    effects: &[],
    title: "Delete a field of one symbol, sheet or label",
    description: "Deletes a user field of one symbol, as the Delete Field button of KiCad's Symbol Properties dialog \
                  does. The mandatory fields (Reference, Value, Footprint, Datasheet, Description) are refused with \
                  KiCad's message. A sheet refuses its Sheetname and Sheetfile fields, a global label its sheet \
                  references.",
    args: &[
        ArgDef::new("id", ArgKind::Id, "The symbol, sheet or label.").required(),
        ArgDef::new("field", ArgKind::Text, "The field name.").required(),
    ],
    kicad_actions: &[],
    run: symbol_field_delete,
};

pub(super) const SYMBOL_FIELD_MOVE: CommandDef = CommandDef {
    name: "symbol.field_move",
    effects: &[],
    title: "Move a field of one sheet or label up or down",
    description: "Swaps a user field of one sheet or label with the field above or below it, as the Move Up and Move                   Down buttons of KiCad's Sheet Properties and Label Properties dialogs do. As in KiCad, the first                   row after the mandatory fields cannot move up, the last row cannot move down, and a mandatory                   field cannot move. A symbol has no such buttons and refuses.",
    args: &[
        ArgDef::new("id", ArgKind::Id, "The sheet or label.").required(),
        ArgDef::new("field", ArgKind::Text, "The field name.").required(),
        ArgDef::new("direction", ArgKind::Text, "Up or down.").values(&["up", "down"]).required(),
    ],
    kicad_actions: &[],
    run: symbol_field_move,
};

enum Owner {
    Symbol(Symbol),
    Sheet(Sheet),
    Label(Label),
}

impl Owner {
    fn fields(&self) -> &[Field] {
        match self {
            Owner::Symbol(symbol) => &symbol.fields,
            Owner::Sheet(sheet) => &sheet.fields,
            Owner::Label(label) => &label.fields,
        }
    }

    fn parent(&self) -> FieldParent {
        match self {
            Owner::Symbol(_) => FieldParent::Symbol,
            Owner::Sheet(_) => FieldParent::Sheet,
            Owner::Label(label) if label.kind == LabelKind::Global => FieldParent::GlobalLabel,
            Owner::Label(_) => FieldParent::Label,
        }
    }

    fn mandatory_count(&self) -> usize {
        match self {
            Owner::Symbol(_) => MANDATORY_FIELDS.len(),
            Owner::Sheet(_) => SHEET_MANDATORY_FIELDS.len(),
            Owner::Label(label) if label.kind == LabelKind::Global => GLOBALLABEL_MANDATORY_FIELDS.len(),
            Owner::Label(_) => 0,
        }
    }

    fn mandatory_message(&self) -> String {
        match self.mandatory_count() {
            1 => "The first field is mandatory.".to_string(),
            count => format!("The first {count} fields are mandatory."),
        }
    }

    fn has_field(&self, name: &str) -> bool {
        self.fields().iter().any(|field| match self {
            Owner::Symbol(_) => field_names_are_duplicates(&field.display_name(), name),
            Owner::Sheet(_) => field_names_are_duplicates_in(&field.display_name(), name, &SHEET_MANDATORY_FIELDS),
            Owner::Label(_) => field_names_are_duplicates_in(&field.display_name(), name, if self.parent() == FieldParent::GlobalLabel { &GLOBALLABEL_MANDATORY_FIELDS } else { &[] }),
        })
    }

    fn row_of(&self, name: &str) -> Option<usize> {
        let parent = self.parent();
        self.fields().iter().position(|field| field.display_name() == name || field.canonical_name(parent) == name)
    }
}

fn owner_of(commit: &Commit, id: Kiid) -> Result<(DocId, Owner), CommandError> {
    let doc = commit.find(id)?;
    let found = match doc {
        DocId::Screen(_) => commit.design().screen(doc).items.iter().find_map(|item| match item {
            SchItem::Symbol(symbol) if symbol.uuid == id => Some(Owner::Symbol(symbol.clone())),
            SchItem::Sheet(sheet) if sheet.uuid == id => Some(Owner::Sheet(sheet.clone())),
            SchItem::Label(label) if label.uuid == id => Some(Owner::Label(label.clone())),
            _ => None,
        }),
        DocId::Board | DocId::DrawingSheet | DocId::Footprint(_) | DocId::SymbolLib(_) => None,
    };
    found.map(|owner| (doc, owner)).ok_or_else(|| CommandError::argument("id", format!("{id} is not a schematic symbol, sheet or label")))
}

fn fields_mut(item: &mut Item) -> Option<&mut Vec<Field>> {
    match item {
        Item::Sch(SchItem::Symbol(symbol)) => Some(&mut symbol.fields),
        Item::Sch(SchItem::Sheet(sheet)) => Some(&mut sheet.fields),
        Item::Sch(SchItem::Label(label)) => Some(&mut label.fields),
        _ => None,
    }
}

fn next_ordinal(fields: &[Field]) -> i32 {
    42 + fields.iter().filter(|field| !field.id.is_mandatory()).count() as i32
}

fn sheet_field(commit: &Commit, sheet: &Sheet, name: &str) -> Field {
    let mut field = Field::new(FieldId::SheetUser, name, 0);
    field.ordinal = next_ordinal(&sheet.fields);
    let size = commit.design().drawing.default_text_size;
    field.text.size.x = size;
    field.text.size.y = size;
    field.text.angle = sheet.fields.iter().find(|field| field.id == FieldId::SheetName).map_or(0.0, |field| field.text.angle);
    field.text.visible = false;
    field
}

fn label_field(commit: &Commit, label: &Label, name: &str) -> Field {
    let mut field = Field::new(FieldId::User, name, next_ordinal(&label.fields));
    let size = commit.design().drawing.default_text_size;
    field.text.size.x = size;
    field.text.size.y = size;
    match label.fields.last() {
        Some(last) => {
            let (text, hyperlink, pos) = (std::mem::take(&mut field.text.text), std::mem::take(&mut field.text.hyperlink), field.text.pos);
            field.text = last.text.clone();
            (field.text.text, field.text.hyperlink, field.text.pos) = (text, hyperlink, pos);
        }
        None => {
            field.text.visible = true;
            field.text.italic = true;
        }
    }
    field
}

fn label_default_name(label: &Label) -> &'static str {
    let only_net_class = label.fields.iter().all(|field| field.id == FieldId::IntersheetRefs || is_netclass_label_field_name(&field.name));
    if only_net_class { "Net Class" } else { "Field" }
}

fn symbol_field_add(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    let (doc, owner) = owner_of(commit, id)?;
    let design = commit.design();
    let default_name = match &owner {
        Owner::Symbol(symbol) => {
            let rows = symbol.fields.len() + design.drawing.template_field_names.iter().filter(|(template, _)| !owner.has_field(template)).count();
            format!("Field{rows}")
        }
        Owner::Sheet(sheet) => format!("Field{}", sheet.fields.len()),
        Owner::Label(label) => label_default_name(label).to_string(),
    };
    let name = match args.opt_text("name") {
        Some(name) if owner.has_field(name) => return Err(CommandError::argument("name", format!("Field name '{name}' already in use."))),
        Some(name) => name.to_string(),
        None => default_name,
    };
    let (field, replaces) = match &owner {
        Owner::Symbol(symbol) => {
            let mut field = new_field(design, symbol, &name);
            field.text.visible = false;
            (field, true)
        }
        Owner::Sheet(sheet) => (sheet_field(commit, sheet, &name), false),
        Owner::Label(label) => (label_field(commit, label, &name), false),
    };
    commit.modify(doc, id, |item| {
        let Some(fields) = fields_mut(item) else { return };
        match fields.iter().position(|existing| replaces && field_names_are_duplicates(&existing.display_name(), &name)) {
            Some(row) => fields[row] = field,
            None => fields.push(field),
        }
    })
}

fn symbol_field_delete(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    let (doc, owner) = owner_of(commit, id)?;
    let name = args.text("field");
    let Some(row) = owner.row_of(name) else {
        return Err(CommandError::argument("field", format!("{id} has no field named {name:?}")));
    };
    if owner.fields()[row].id.is_mandatory() {
        return Err(CommandError::argument("field", owner.mandatory_message()));
    }
    commit.modify(doc, id, |item| {
        if let Some(fields) = fields_mut(item) {
            fields.remove(row);
        }
    })
}

fn symbol_field_move(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    let (doc, owner) = owner_of(commit, id)?;
    if matches!(owner, Owner::Symbol(_)) {
        return Err(CommandError::bad_argument("id", "a symbol has no Move Up and Move Down for its fields"));
    }
    let name = args.text("field");
    let Some(row) = owner.row_of(name) else {
        return Err(CommandError::argument("field", format!("{id} has no field named {name:?}")));
    };
    let (mandatory, count) = (owner.mandatory_count(), owner.fields().len());
    let to = match args.text("direction") {
        "up" if row > mandatory => row - 1,
        "down" if row >= mandatory && row + 1 < count => row + 1,
        direction => return Err(CommandError::argument("field", format!("the field {name:?} cannot move {direction}"))),
    };
    commit.modify(doc, id, |item| {
        if let Some(fields) = fields_mut(item) {
            fields.swap(row, to);
        }
    })
}
