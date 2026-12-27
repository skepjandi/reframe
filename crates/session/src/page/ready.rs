//! The pages that come with reframe. All were made for it and hold nothing of anybody else.

pub struct Ready {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub html: &'static str,
}

macro_rules! ready {
    ($($id:literal $name:literal $description:literal)*) => {
        &[$(Ready {
            id: $id,
            name: $name,
            description: $description,
            html: include_str!(concat!("../../../../assets/pages/", $id, ".html")),
        }),*]
    };
}

pub const READY: &[Ready] = ready! {
    "table" "Table" "Rows that come one after another"
    "list" "Numbered list" "Points that come one after another"
    "comparison" "Two sides" "Two things next to each other, with a number each"
    "quote" "Large quote" "A sentence and who said it"
    "code" "Lines of code" "A window with code that comes line by line"
    "app-screen" "App screen" "A phone with a list, and words beside it"
};

pub fn ready(id: &str) -> Option<&'static Ready> {
    READY.iter().find(|page| page.id == id)
}
