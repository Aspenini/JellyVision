use super::scroller;
use crate::parts::{CAPTION, GAP, Room, Tile, choices, empty};
use crate::state::{Page, Ui};
use crate::theme::font;
use jellyvision_core::{Filter, Sort};
use rune::{El, Tx, col, el, row, text};

const SORTS: [(Sort, &str); 4] =
    [(Sort::Name, "Name"), (Sort::Added, "Recently added"), (Sort::Year, "Year"), (Sort::Rating, "Rating")];
const FILTERS: [(Filter, &str); 3] =
    [(Filter::All, "All"), (Filter::Unwatched, "Unwatched"), (Filter::Favorites, "Favourites")];

pub(super) fn view(s: &Ui, room: Room, id: &str) -> El {
    let t = &s.theme;
    let name = s.libraries.iter().find(|l| l.id == id).map_or("", |l| l.name.as_str());
    let page = scroller(s, room, Page::Library(id.to_owned()).key());
    let Some(shelf) = s.shelf.as_ref().filter(|x| x.id == id) else { return page };

    let count = match (shelf.cards.len(), shelf.syncing) {
        (n, true) => format!("{n} so far, still loading"),
        (1, _) => "1 title".into(),
        (n, _) => format!("{n} titles"),
    };
    let heading = row()
        .items_baseline()
        .gap(14.0)
        .child(text(name.to_owned()).font(font::PAGE).color(t.text))
        .child(text(count).font(font::META).color(t.faint));
    let (sort, filter) = (shelf.sort, shelf.filter);
    let controls = row()
        .gap(28.0)
        .flex_wrap()
        .child(choices(s, "sort", "Sort by", &SORTS, sort, move |s, sort, tx| s.arrange(sort, filter, tx)))
        .child(choices(s, "filter", "Show", &FILTERS, filter, move |s, filter, tx| s.arrange(sort, filter, tx)));
    let page =
        page.child(col().pl(room.left()).pr(room.gutter).pt(34.0).pb(24.0).gap(18.0).child(heading).child(controls));

    if shelf.cards.is_empty() {
        let message = match (shelf.syncing, filter) {
            (true, _) => empty(
                s,
                "Loading this library",
                "Titles appear here as they arrive. Next time they'll be here at once.",
            ),
            (_, Filter::All) => {
                empty(s, "This library is empty", "Add something to it on your server and it will show up here.")
            }
            (_, Filter::Unwatched) => empty(s, "Nothing left to watch", "You've seen everything in this library."),
            (_, Filter::Favorites) => {
                empty(s, "No favourites yet", "Mark a title with the heart on its page to find it here.")
            }
        };
        return page.child(row().pl(room.left()).pt(40.0).child(message));
    }

    let target = room.poster();
    let cols = (((room.content() + GAP) / (target + GAP)).floor() as usize).max(2);
    let w = ((room.content() - GAP * (cols - 1) as f32) / cols as f32).floor();
    let h = (w * 1.5).round();
    page.child(
        col()
            .key("grid")
            .w_full()
            .pl(room.left())
            .pr(room.gutter)
            .gap(GAP)
            .virtual_grid(
                shelf.cards.len(),
                (w, h + CAPTION),
                |s: &Ui, i| s.shelf.as_ref().and_then(|x| Some(x.cards.get(i)?.id.as_str())).unwrap_or_default().into(),
                move |s: &Ui, i| {
                    let Some(card) = s.shelf.as_ref().and_then(|x| x.cards.get(i)) else { return el() };
                    let id = card.id.clone();
                    Tile::card(s, card, w)
                        .build(s, w, h)
                        .on_press(move |s: &mut Ui, tx: &mut Tx| s.open(Page::Detail(id.clone()), tx))
                },
            )
            .virtual_grid_cols(cols)
            .virtual_rows_version((shelf.version, cols))
            .virtual_overscan(0.75, 1.0),
    )
    .child(el().h(room.foot()))
}
