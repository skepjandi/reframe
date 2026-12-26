//! Starting a project: a video, a photo or a design. All three are the same kind of file. A photo or a
//! design has an empty timeline and one still, which is what the editor opens.

use std::path::{Path, PathBuf};

use reframe_core::brand::Brand;
use reframe_core::canvas::MIN_DIMENSION;
use reframe_core::color::Role;
use reframe_core::graphic::{Fit, Graphic};
use reframe_core::history::History;
use reframe_core::still::{Still, canvas_like, everywhere, fits, nearest_size, purpose};
use reframe_core::store::ProjectStore;
use reframe_core::{
    AssetKind, Canvas, FrameRate, Id, Operation, Project, ProjectKind, Rgba, Ticks, apply,
};
use reframe_media::ImageSource;
use reframe_vector::Imported;

use crate::error::{AppError, Result};
use crate::state::inspect_media;

/// What a new project is.
#[derive(Debug, Clone, PartialEq)]
pub struct NewProject {
    /// Without one a photo gives its own, and anything else is "Untitled".
    pub name: Option<String>,
    pub kind: ProjectKind,
    /// Of the video or the design.
    pub size: Option<(u32, u32)>,
    pub fps: FrameRate,
    /// What a design is for: the id of a purpose. It gives the size when none is given.
    pub purpose: Option<String>,
    /// The file of a photo project. It gives the size.
    pub photo: Option<PathBuf>,
    /// An SVG file that a design begins with. It gives the size.
    pub drawing: Option<PathBuf>,
}

impl Default for NewProject {
    fn default() -> NewProject {
        NewProject {
            name: None,
            kind: ProjectKind::Video,
            size: None,
            fps: FrameRate::FPS_30,
            purpose: None,
            photo: None,
            drawing: None,
        }
    }
}

impl NewProject {
    pub fn name(&self) -> String {
        let file = self.photo.as_deref().or(self.drawing.as_deref());
        let of_photo = file.and_then(Path::file_stem);
        let of_photo = of_photo.map(|stem| stem.to_string_lossy().into_owned());
        let name = self.name.clone().filter(|name| !name.trim().is_empty());
        name.or(of_photo).unwrap_or_else(|| "Untitled".to_owned())
    }

    /// The size of the first picture, or of the video.
    fn sides(&self) -> Result<(u32, u32)> {
        if let (ProjectKind::Photo, Some(photo)) = (self.kind, &self.photo) {
            return photo_size(photo);
        }
        if self.kind == ProjectKind::Photo {
            return Err(AppError::invalid("choose a photo"));
        }
        let purpose = self.purpose.as_deref().map(|id| {
            let found = purpose::PURPOSES.iter().find(|purpose| purpose.id == id);
            found.ok_or_else(|| AppError::missing(format!("no still is for {id:?}")))
        });
        let offered = purpose
            .transpose()?
            .and_then(|purpose| purpose.sizes.first());
        let size = self.size.or(offered.map(|[w, h]| (*w, *h)));
        let (width, height) = size.ok_or_else(|| AppError::invalid("choose a size"))?;
        if self.kind == ProjectKind::Design && fits(width, height, 1).is_err() {
            let reason = format!("no design can have {width} × {height} pixels");
            return Err(AppError::invalid(reason));
        }
        Ok((width, height))
    }

    /// The project before anything is in it.
    fn empty(&self, (width, height): (u32, u32), brand: Option<Box<Brand>>) -> Result<Project> {
        let (width, height) = match self.kind {
            ProjectKind::Video => (width, height),
            ProjectKind::Photo | ProjectKind::Design => canvas_like(width, height),
        };
        let mut project = Project::new(&self.name(), Canvas::new(width, height, self.fps))?;
        project.brand = brand;
        if self.kind != ProjectKind::Video {
            apply(&mut project, Operation::SetProjectKind { kind: self.kind })?;
        }
        Ok(project)
    }

    fn still(&self, (width, height): (u32, u32), project: &Project, photo: Option<Id>) -> Still {
        let (wide, high) = (f64::from(width), f64::from(height));
        let mut graphic = Graphic::new(wide, high);
        graphic
            .nodes
            .extend(photo.map(|photo| everywhere(photo, wide, high)));
        let mut still = Still::new(project.name.clone(), width, height, graphic);
        still.purpose.clone_from(&self.purpose);
        let brand = project.brand.as_ref().filter(|_| photo.is_none());
        let ground = brand.map(|brand| brand.colors.get(Role::Background));
        still.background = match ground {
            Some(color) => color.with_role(Role::Background),
            // A photo that is see-through stays so; a design begins as white paper.
            None if photo.is_some() => Rgba::new(0, 0, 0, 0),
            None => Rgba::WHITE,
        };
        still
    }

    /// A project in memory. A photo needs a folder to be copied to.
    pub fn in_memory(&self, brand: Option<Box<Brand>>) -> Result<Project> {
        if self.drawing.is_some() {
            return Err(AppError::state("choose a folder for the project first"));
        }
        if self.kind == ProjectKind::Photo {
            return Err(AppError::state("choose a folder for the project first"));
        }
        let size = self.sides()?;
        let mut project = self.empty(size, brand)?;
        if self.kind == ProjectKind::Design {
            let still = Box::new(self.still(size, &project, None));
            apply(&mut project, Operation::AddStill { still })?;
        }
        Ok(project)
    }

    /// A project in `folder`, saved. When something is wrong nothing is left there.
    pub fn in_folder(&self, folder: &Path, brand: Option<Box<Brand>>) -> Result<ProjectStore> {
        if self.kind != ProjectKind::Photo && self.drawing.is_none() {
            return Ok(ProjectStore::create(folder, self.in_memory(brand)?)?);
        }
        let drawing = match &self.drawing {
            Some(_) if self.kind != ProjectKind::Design => {
                return Err(AppError::invalid("only a design begins with an SVG file"));
            }
            Some(file) => Some(crate::vector::read(file)?),
            None => None,
        };
        let size = match &drawing {
            Some(drawing) => nearest_size(drawing.graphic.width, drawing.graphic.height),
            None => self.sides()?,
        };
        let project = self.empty(size, brand)?;
        let was_there = folder.exists();
        let made = ProjectStore::create(folder, project)?;
        let filled = match drawing {
            Some(drawing) => self.with_drawing(made, size, drawing),
            None => self.with_photo(made, size),
        };
        filled.inspect_err(|_| {
            if !was_there {
                let _ = std::fs::remove_dir_all(folder);
            }
        })
    }

    fn with_drawing(
        &self,
        mut store: ProjectStore,
        size: (u32, u32),
        drawing: Imported,
    ) -> Result<ProjectStore> {
        let mut assets = Vec::with_capacity(drawing.pictures.len());
        for picture in &drawing.pictures {
            let kept = crate::vector::keep(picture);
            let kept = kept.map_err(|error| AppError::io("keeping a picture", error))?;
            assets.push(store.import_media_as(&kept, Some(AssetKind::Image))?);
        }
        let mut still = self.still(size, store.project(), None);
        still.background = Rgba::new(0, 0, 0, 0);
        let mut graphic = drawing.graphic;
        crate::vector::take_pictures(&mut graphic, &assets);
        graphic.fit = Fit::Canvas;
        still.clip.kind = reframe_core::ClipKind::Graphic(Box::new(graphic));
        let still = Box::new(still);
        store.apply(Operation::AddStill { still }, None)?;
        store.adopt_history(History::default());
        store.save()?;
        Ok(store)
    }

    fn with_photo(&self, mut store: ProjectStore, size: (u32, u32)) -> Result<ProjectStore> {
        let photo = self.photo.as_deref();
        let photo = photo.ok_or_else(|| AppError::invalid("choose a photo"))?;
        let asset = store.import_media_as(photo, Some(AssetKind::Image))?;
        let still = Box::new(self.still(size, store.project(), Some(asset)));
        store.apply(Operation::AddStill { still }, None)?;
        // It begins with the photo; there is nothing before it to go back to.
        store.adopt_history(History::default());
        store.save()?;
        Ok(store)
    }
}

/// The size of a photo as it is shown, made smaller when no picture can be that large.
fn photo_size(photo: &Path) -> Result<(u32, u32)> {
    let kind = inspect_media(photo).map_err(AppError::invalid)?;
    if kind != AssetKind::Image {
        return Err(AppError::invalid("choose a photo, not a video or a sound"));
    }
    let picture = ImageSource::open(photo)?;
    let frame = picture.frame_at(Ticks::ZERO);
    if frame.width().min(frame.height()) < MIN_DIMENSION {
        return Err(AppError::invalid("this photo is too small to work on"));
    }
    let (width, height) = nearest_size(f64::from(frame.width()), f64::from(frame.height()));
    match fits(width, height, 1) {
        Ok(()) => Ok((width, height)),
        Err(_) => Err(AppError::invalid("this photo is too small to work on")),
    }
}
