//! The episodes in the player, season by season. One season is open at a
//! time, at first the one that is playing.

use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::*;

use super::Player;
use crate::library::{Item, Shape};
use crate::theme::{self, size as ts};
use crate::ui;

/// So many rows are measured at once, for a scroll bar that is right.
const FEW: usize = 200;

#[derive(Clone, Debug, PartialEq)]
enum Line {
    Season {
        season: Option<i64>,
        /// Its first episode in the queue.
        first: usize,
        episodes: usize,
        watched: usize,
    },
    Episode(usize),
}

/// The rows to show. `open`: the season with its episodes. One season alone
/// needs no line of its own.
fn lines(queue: &[Item], open: Option<Option<i64>>) -> Vec<Line> {
    let mut l = vec![];
    let mut first = 0;
    for all in queue.chunk_by(|a, b| a.season == b.season) {
        let season = all[0].season;
        let alone = all.len() == queue.len();
        if !alone {
            l.push(Line::Season {
                season,
                first,
                episodes: all.len(),
                watched: all.iter().filter(|e| e.user_data.played).count(),
            });
        }
        if alone || open == Some(season) {
            l.extend((first..first + all.len()).map(Line::Episode));
        }
        first += all.len();
    }
    l
}

pub(super) struct Episodes {
    pub(super) open: Option<Option<i64>>,
    lines: Vec<Line>,
    list: ListState,
}

impl Default for Episodes {
    fn default() -> Self {
        Self {
            open: None,
            lines: vec![],
            list: ListState::new(0, ListAlignment::Top, px(200.)),
        }
    }
}

impl Player {
    /// Opens the season that is playing, with the episode in view.
    pub(super) fn find_episode(&mut self) {
        self.episodes.open = Some(self.item().season);
        let now = Line::Episode(self.at);
        // Two rows above it, to see where it is.
        self.regroup(|l| Some(l.iter().position(|l| *l == now)?.saturating_sub(2)));
    }

    /// The same season stays open, with other episodes or other marks.
    fn regroup(&mut self, top: impl FnOnce(&[Line]) -> Option<usize>) {
        let e = &mut self.episodes;
        e.lines = lines(&self.queue, e.open);
        e.list = ListState::new(e.lines.len(), ListAlignment::Top, px(200.));
        if e.lines.len() <= FEW {
            e.list = e.list.clone().measure_all();
        }
        if let Some(item_ix) = top(&e.lines) {
            e.list.scroll_to(ListOffset {
                item_ix,
                offset_in_item: px(0.),
            });
        }
    }

    fn turn_season(&mut self, season: Option<i64>, cx: &mut Context<Self>) {
        let e = &mut self.episodes;
        e.open = match e.open == Some(season) {
            true => None,
            false => Some(season),
        };
        // The line that was clicked stays in sight when a long season above
        // it closes.
        self.regroup(|l| {
            let at = l
                .iter()
                .position(|l| matches!(l, Line::Season { season: s, .. } if *s == season))?;
            Some(at.saturating_sub(1))
        });
        self.wake();
        cx.notify();
    }

    pub(super) fn episode_list(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.episodes.list.clone();
        let rows = list(
            state.clone(),
            cx.processor(
                |this, n: usize, _, cx| match this.episodes.lines.get(n).cloned() {
                    Some(Line::Season {
                        season,
                        first,
                        episodes,
                        watched,
                    }) => this.season_row(season, first, episodes, watched, cx),
                    Some(Line::Episode(i)) => this.episode_row(i, cx),
                    None => div().into_any_element(),
                },
            ),
        )
        .size_full();
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .pb_2()
            .child(rows)
            .vertical_scrollbar(&state)
    }

    fn season_row(
        &self,
        season: Option<i64>,
        first: usize,
        episodes: usize,
        watched: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.episodes.open == Some(season);
        let now = (first..first + episodes).contains(&self.at);
        let name = match season {
            Some(0) => "Specials".into(),
            Some(n) => format!("Season {n}"),
            None => {
                let name = self.queue.get(first).and_then(|e| e.season_name.clone());
                name.unwrap_or_else(|| "Other".into())
            }
        };
        let count = match episodes {
            1 => "1 episode".to_owned(),
            n => format!("{n} episodes"),
        };
        let arrow = if open {
            "chevron-down"
        } else {
            "chevron-right"
        };
        h_flex()
            .id(("season", first))
            .w(px(384.))
            .h(px(44.))
            .mx_2()
            .px_2()
            .gap_2()
            .rounded(px(8.))
            .cursor_pointer()
            .hover(|s| s.bg(theme::glass_hover()))
            .child(ui::icon(arrow).size(px(18.)).flex_shrink_0())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name),
            )
            .child(
                h_flex()
                    .gap_1()
                    .flex_shrink_0()
                    .text_size(px(ts::SMALL))
                    .text_color(theme::text_2())
                    .when(now, |d| {
                        d.child(ui::icon("play").size(px(14.)))
                            .child("Now")
                            .child("·")
                    })
                    .when(watched == episodes, |d| {
                        d.child(ui::icon("check").size(px(14.)))
                    })
                    .child(count),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.turn_season(season, cx)))
            .into_any_element()
    }

    fn episode_row(&self, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let e = self.queue[i].clone();
        let on = i == self.at;
        let still = ui::art(&self.pictures, e.picture(Shape::Still), cx);
        h_flex()
            .id(i)
            .w(px(384.))
            .h(px(76.))
            .mx_2()
            .px_2()
            .gap_3()
            .rounded(px(8.))
            .cursor_pointer()
            .when(on, |d| d.bg(theme::glass()))
            .hover(|s| s.bg(theme::glass_hover()))
            .child(
                still
                    .w(px(107.))
                    .h(px(60.))
                    .rounded(px(8.))
                    .flex_shrink_0()
                    .when_some(e.progress(), |d, p| d.child(ui::progress(p))),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(e.name.clone()),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .text_size(px(ts::SMALL))
                            .text_color(theme::text_2())
                            .child(e.code())
                            .when(on, |d| d.child(ui::icon("play").size(px(14.))).child("Now"))
                            .when(!on && e.user_data.played, |d| {
                                d.child(ui::icon("check").size(px(14.))).child("Watched")
                            }),
                    ),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if i != this.at {
                    this.go(i, cx);
                }
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{lines, Line};
    use crate::library::Item;

    #[allow(clippy::field_reassign_with_default)]
    fn queue(seasons: &[Option<i64>]) -> Vec<Item> {
        let one = |s: &Option<i64>| {
            let mut e = Item::default();
            e.season = *s;
            e
        };
        seasons.iter().map(one).collect()
    }

    fn words(l: &[Line]) -> Vec<String> {
        l.iter()
            .map(|l| match l {
                Line::Season {
                    season,
                    first,
                    episodes,
                    watched,
                } => format!("{season:?} at {first}, {watched} of {episodes}"),
                Line::Episode(i) => i.to_string(),
            })
            .collect()
    }

    #[test]
    fn only_the_open_season_shows_its_episodes() {
        let mut q = queue(&[Some(0), Some(1), Some(1), Some(2), Some(2), None]);
        q[1].user_data.played = true;
        assert_eq!(
            words(&lines(&q, Some(Some(2)))),
            [
                "Some(0) at 0, 0 of 1",
                "Some(1) at 1, 1 of 2",
                "Some(2) at 3, 0 of 2",
                "3",
                "4",
                "None at 5, 0 of 1"
            ]
        );
        assert_eq!(lines(&q, None).len(), 4, "all closed");
        assert_eq!(words(&lines(&q, Some(None))).last().unwrap(), "5");
    }

    #[test]
    fn one_season_alone_is_a_plain_list() {
        let q = queue(&[Some(1), Some(1)]);
        assert_eq!(words(&lines(&q, None)), ["0", "1"]);
        assert!(lines(&[], None).is_empty());
    }
}
