//! What stills are for, with the rules of those who take them.
//!
//! Every number is from the page in `source`, read on the day in `checked`. Rules change: Apple asks
//! for another size than a year ago, and YouTube takes files 25 times as large. Read the page again
//! before you change a number, and set the day.

use serde::Serialize;

/// How a still is stored in a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Png,
    Jpeg,
    Webp,
}

impl Format {
    pub const ALL: [Format; 3] = [Format::Png, Format::Jpeg, Format::Webp];

    pub fn extension(self) -> &'static str {
        match self {
            Format::Png => "png",
            Format::Jpeg => "jpg",
            Format::Webp => "webp",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Format::Png => "PNG",
            Format::Jpeg => "JPEG",
            Format::Webp => "WebP",
        }
    }
}

/// A part of the picture that others cover or cut off, as fractions of it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Covered {
    pub by: &'static str,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

const fn covered(by: &'static str, x: f64, y: f64, width: f64, height: f64) -> Covered {
    Covered {
        by,
        x,
        y,
        width,
        height,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Purpose {
    pub id: &'static str,
    pub name: &'static str,
    /// The first one is what a new still gets.
    pub sizes: &'static [[u32; 2]],
    pub allowed: Allowed,
    /// Files of one set in one language.
    pub count: [usize; 2],
    /// For one file.
    pub bytes: u64,
    /// The first one is what is written when nothing else is asked for.
    pub formats: &'static [Format],
    pub see_through: bool,
    pub covered: &'static [Covered],
    pub source: &'static str,
    pub checked: &'static str,
}

/// Which sizes are taken, besides those that are offered.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Allowed {
    /// Only these, upright or lying.
    Listed,
    /// Only these, as they are.
    Exactly,
    /// Sides from `least` to `most`, and a width of so many times the height, from and to.
    Within {
        least: [u32; 2],
        most: [u32; 2],
        shape: [f64; 2],
    },
}

const MB: u64 = 1_000_000;
const DAY: &str = "2026-12-25";
const APPLE: &str = "https://developer.apple.com/help/app-store-connect/reference/app-information/screenshot-specifications/";
const PLAY: &str = "https://support.google.com/googleplay/android-developer/answer/9866151";
const INSTAGRAM: &str = "https://developers.facebook.com/documentation/instagram-platform/instagram-graph-api/reference/ig-user/media";
const YOUTUBE: &str = "https://support.google.com/youtube/answer/72431";
const LINKS: &str = "https://developers.facebook.com/docs/sharing/webmasters/images";
const WIDE: f64 = 16.0 / 9.0;
const TALL: f64 = 9.0 / 16.0;
const PHOTO: &[Format] = &[Format::Jpeg, Format::Png];
const SCREEN: &[Format] = &[Format::Png, Format::Jpeg];

/// About what Meta asks to keep free in stories and Reels.
const FULL_SCREEN: &[Covered] = &[
    covered("the name on top", 0.0, 0.0, 1.0, 0.14),
    covered("buttons and the reply", 0.0, 0.65, 1.0, 0.35),
];

const fn apple(id: &'static str, name: &'static str, sizes: &'static [[u32; 2]]) -> Purpose {
    Purpose {
        id,
        name,
        sizes,
        allowed: Allowed::Listed,
        count: [1, 10],
        // The page names no limit.
        bytes: u64::MAX,
        formats: SCREEN,
        see_through: false,
        covered: &[],
        source: APPLE,
        checked: DAY,
    }
}

const fn play(id: &'static str, name: &'static str, sizes: &'static [[u32; 2]]) -> Purpose {
    Purpose {
        source: PLAY,
        bytes: 8 * MB,
        ..apple(id, name, sizes)
    }
}

const fn social(id: &'static str, name: &'static str, sizes: &'static [[u32; 2]]) -> Purpose {
    Purpose {
        id,
        name,
        sizes,
        allowed: Allowed::Exactly,
        count: [1, 10],
        bytes: 8 * MB,
        formats: &[Format::Jpeg],
        see_through: false,
        covered: &[],
        source: INSTAGRAM,
        checked: DAY,
    }
}

pub const PURPOSES: &[Purpose] = &[
    Purpose {
        allowed: Allowed::Within {
            least: [640, 360],
            most: [7680, 4320],
            shape: [WIDE * 0.99, WIDE * 1.01],
        },
        count: [1, 200],
        bytes: 50 * MB,
        formats: PHOTO,
        // Nobody writes how large the label is; this is about what is seen.
        covered: &[covered("the length of the video", 0.86, 0.86, 0.14, 0.14)],
        source: YOUTUBE,
        ..social(
            "youtube",
            "YouTube thumbnail",
            &[[3840, 2160], [1920, 1080], [1280, 720]],
        )
    },
    Purpose {
        allowed: Allowed::Within {
            least: [360, 640],
            most: [4320, 7680],
            shape: [TALL * 0.99, TALL * 1.01],
        },
        count: [1, 200],
        bytes: 50 * MB,
        formats: PHOTO,
        source: YOUTUBE,
        ..social("youtube_short", "YouTube Short thumbnail", &[[2160, 3840]])
    },
    Purpose {
        // Shared to the feed, only the square in the middle is left of it.
        covered: &[
            covered("cut off in the feed", 0.0, 0.0, 1.0, 0.21875),
            covered("cut off in the feed", 0.0, 0.78125, 1.0, 0.21875),
        ],
        ..social("reels_cover", "Reels cover", &[[1080, 1920]])
    },
    Purpose {
        covered: FULL_SCREEN,
        source: "https://www.facebook.com/business/ads-guide/update/image/instagram-story",
        ..social("story", "Story", &[[1080, 1920]])
    },
    Purpose {
        allowed: Allowed::Within {
            least: [320, 168],
            most: [1440, 1800],
            shape: [0.8, 1.91],
        },
        ..social("post", "Post", &[[1080, 1080], [1080, 1350], [1080, 566]])
    },
    Purpose {
        allowed: Allowed::Within {
            least: [600, 315],
            most: [4000, 4000],
            shape: [1.85, 1.95],
        },
        count: [1, 200],
        formats: PHOTO,
        source: LINKS,
        ..social("link", "Link preview", &[[1200, 630]])
    },
    apple(
        "app_store_iphone",
        "App Store, iPhone",
        &[[1206, 2622], [1179, 2556]],
    ),
    apple(
        "app_store_iphone_large",
        "App Store, large iPhone",
        &[[1320, 2868], [1290, 2796], [1260, 2736]],
    ),
    apple(
        "app_store_iphone_duo",
        "App Store, iPhone Duo",
        &[[2007, 2853], [1398, 2034]],
    ),
    apple(
        "app_store_ipad",
        "App Store, iPad",
        &[[2064, 2752], [2048, 2732]],
    ),
    Purpose {
        allowed: Allowed::Exactly,
        ..apple(
            "app_store_mac",
            "Mac App Store",
            &[[2880, 1800], [2560, 1600], [1440, 900], [1280, 800]],
        )
    },
    Purpose {
        allowed: Allowed::Within {
            least: [320, 320],
            most: [3840, 3840],
            shape: [1.0 / 2.3, 2.3],
        },
        count: [2, 8],
        ..play(
            "play_phone",
            "Google Play, phone",
            &[[1080, 1920], [1920, 1080]],
        )
    },
    Purpose {
        allowed: Allowed::Within {
            least: [1080, 1080],
            most: [7680, 7680],
            shape: [1.0 / 2.3, 2.3],
        },
        count: [4, 8],
        ..play(
            "play_tablet",
            "Google Play, tablet",
            &[[1920, 1080], [1080, 1920]],
        )
    },
    Purpose {
        allowed: Allowed::Exactly,
        count: [1, 1],
        bytes: u64::MAX,
        ..play(
            "play_feature",
            "Google Play, feature graphic",
            &[[1024, 500]],
        )
    },
    Purpose {
        allowed: Allowed::Exactly,
        count: [1, 1],
        bytes: 1024 * 1024,
        formats: &[Format::Png],
        see_through: true,
        ..play("play_icon", "Google Play, icon", &[[512, 512]])
    },
];

/// Rules for a video.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct VideoRules {
    pub sizes: &'static [[u32; 2]],
    pub seconds: [f64; 2],
    /// At most.
    pub frame_rate: f64,
    pub bytes: u64,
    pub source: &'static str,
    pub checked: &'static str,
}

/// 30 seconds at the rate that Apple names have about 45 MB, far below its limit.
pub const APP_PREVIEW: VideoRules = VideoRules {
    sizes: &[
        [886, 1920],
        [1920, 886],
        [1080, 1920],
        [1920, 1080],
        [1200, 1600],
        [1600, 1200],
    ],
    seconds: [15.0, 30.0],
    frame_rate: 30.0,
    bytes: 500 * MB,
    source: "https://developer.apple.com/help/app-store-connect/reference/app-information/app-preview-specifications/",
    checked: DAY,
};

impl VideoRules {
    /// The size with the shape of a canvas.
    pub fn size_for(&self, width: u32, height: u32) -> Option<[u32; 2]> {
        let shape = |w: u32, h: u32| f64::from(w) / f64::from(h);
        let near = |[w, h]: &&[u32; 2]| (shape(*w, *h) / shape(width, height) - 1.0).abs() < 0.01;
        self.sizes.iter().find(near).copied()
    }
}

pub fn find(id: &str) -> Option<&'static Purpose> {
    PURPOSES.iter().find(|purpose| purpose.id == id)
}

/// A file, before it is written.
#[derive(Debug, Clone, PartialEq)]
pub struct Made {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    pub format: Format,
    /// Some of it can be seen through.
    pub see_through: bool,
}

impl Purpose {
    pub fn takes_size(&self, width: u32, height: u32) -> bool {
        let is = |[w, h]: &[u32; 2]| (*w, *h) == (width, height);
        let turned = |[w, h]: &[u32; 2]| (*h, *w) == (width, height);
        let listed = self.sizes.iter().any(is);
        match self.allowed {
            Allowed::Exactly => listed,
            Allowed::Listed => listed || self.sizes.iter().any(turned),
            Allowed::Within { least, most, shape } => {
                let within = |side: u32, i: usize| (least[i]..=most[i]).contains(&side);
                let is = f64::from(width) / f64::from(height);
                within(width, 0) && within(height, 1) && (shape[0]..=shape[1]).contains(&is)
            }
        }
    }

    fn sizes_in_words(&self) -> String {
        let size = |[w, h]: &[u32; 2]| format!("{w} × {h}");
        let sizes: Vec<String> = self.sizes.iter().map(size).collect();
        sizes.join(", ")
    }

    /// The first rule a file breaks, in words.
    pub fn refuses(&self, file: &Made) -> Option<String> {
        let name = self.name;
        if !self.formats.contains(&file.format) {
            let taken: Vec<&str> = self.formats.iter().map(|format| format.name()).collect();
            return Some(format!("{name} takes {}", taken.join(" and ")));
        }
        if !self.takes_size(file.width, file.height) {
            let (width, height) = (file.width, file.height);
            let sizes = self.sizes_in_words();
            return Some(format!(
                "it has {width} × {height} pixels, and {name} asks for {sizes}"
            ));
        }
        if file.see_through && !self.see_through {
            return Some(format!("{name} takes no picture that can be seen through"));
        }
        if file.bytes > self.bytes {
            let mb = |bytes: u64| bytes as f64 / MB as f64;
            return Some(format!(
                "it has {:.1} MB, and {name} takes {:.0} MB",
                mb(file.bytes),
                mb(self.bytes)
            ));
        }
        None
    }

    /// What is wrong with the number of files of one set.
    pub fn refuses_count(&self, files: usize) -> Option<String> {
        let [least, most] = self.count;
        let name = self.name;
        match files {
            n if n < least => Some(format!("{name} wants at least {least} pictures, not {n}")),
            n if n > most => Some(format!("{name} takes at most {most} pictures, not {n}")),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(width: u32, height: u32) -> Made {
        Made {
            name: "a.png".to_owned(),
            width,
            height,
            bytes: 1000,
            format: Format::Png,
            see_through: false,
        }
    }

    #[test]
    fn every_purpose_takes_what_it_offers_and_names_its_source() {
        for purpose in PURPOSES {
            for [width, height] in purpose.sizes {
                let file = Made {
                    format: purpose.formats[0],
                    ..made(*width, *height)
                };
                assert_eq!(purpose.refuses(&file), None, "{}", purpose.id);
                assert_eq!(super::super::fits(*width, *height, 1), Ok(()));
            }
            assert!(purpose.source.starts_with("https://"));
            assert_eq!(find(purpose.id), Some(purpose));
        }
    }

    #[test]
    fn a_preview_gets_the_size_of_its_shape() {
        assert_eq!(APP_PREVIEW.size_for(1320, 2868), Some([886, 1920]));
        assert_eq!(APP_PREVIEW.size_for(3840, 2160), Some([1920, 1080]));
        assert_eq!(APP_PREVIEW.size_for(1080, 1080), None);
    }

    #[test]
    fn a_file_that_breaks_a_rule_is_refused_with_the_rule() {
        let store = find("app_store_iphone").unwrap();
        assert_eq!(store.refuses(&made(2556, 1179)), None, "lying");
        let old = store.refuses(&made(1242, 2208)).unwrap();
        assert!(old.contains("1206 × 2622"), "{old}");
        let clear = Made {
            see_through: true,
            ..made(1206, 2622)
        };
        assert!(store.refuses(&clear).unwrap().contains("seen through"));
        let webp = Made {
            format: Format::Webp,
            ..made(1206, 2622)
        };
        assert!(store.refuses(&webp).unwrap().contains("PNG and JPEG"));
        let play = find("play_phone").unwrap();
        assert!(play.refuses(&made(1080, 2622)).is_some(), "too long");
        let heavy = Made {
            bytes: 9 * MB,
            ..made(1080, 1920)
        };
        assert!(play.refuses(&heavy).unwrap().contains("9.0 MB"));
        assert!(play.refuses_count(1).is_some());
        assert!(play.refuses_count(9).is_some());
        assert_eq!(play.refuses_count(8), None);
    }
}
