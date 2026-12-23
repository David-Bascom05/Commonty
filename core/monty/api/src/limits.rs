//! Every limit is a number, and the numbers are the fleet settings'
//! (monty.md, Rules it keeps): the core passes the fleet's values, tests and
//! tools use [`Limits::default`].

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    /// `AppState.summary`
    pub summary_bytes: usize,
    pub selection: usize,
    pub visible: usize,
    pub fields: usize,
    /// one `Field.value`
    pub field_value_bytes: usize,
    pub item_title_bytes: usize,
    pub item_description_bytes: usize,
    pub title_bytes: usize,
    pub description_bytes: usize,
    pub aliases: usize,
    pub alias_bytes: usize,
    pub id_bytes: usize,
    /// the largest `text(max)` a parameter may declare
    pub text_param_max: u32,
    /// steps in a routine, nested ones included
    pub routine_steps: usize,
    pub routine_depth: usize,
    pub ask_buttons: usize,
    /// no `wait` may be longer, and every `wait` has an end
    pub wait_secs_max: u32,
    pub places: usize,
    pub actions: usize,
    pub routines: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            summary_bytes: 600,
            selection: 20,
            visible: 20,
            fields: 20,
            field_value_bytes: 300,
            item_title_bytes: 200,
            item_description_bytes: 300,
            title_bytes: 80,
            description_bytes: 300,
            aliases: 8,
            alias_bytes: 40,
            id_bytes: 64,
            text_param_max: 4096,
            routine_steps: 50,
            routine_depth: 3,
            ask_buttons: 4,
            wait_secs_max: 300,
            places: 200,
            actions: 100,
            routines: 100,
        }
    }
}
