//! `noosphere beads`: speaks for a project whose work is kept in Beads
//! (DESIGN.md, Pattern 2). It polls `bd` for new issues, raises each new
//! piece of work with the ambassador as an issue assigned to it, and holds
//! the work on that issue; and it hands the ambassador each mesh message
//! the same way. See `noosphere_client::beads` for how.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Result, bail};
use noosphere_client::beads::BeadsQueue;
use noosphere_client::{Connection, ProjectConfig};

use crate::factory::Factory;

pub async fn run(file: PathBuf, project: ProjectConfig) -> Result<()> {
    let Some(cfg) = project.beads.clone() else {
        bail!(
            "{} has no \"beads\" section: it needs at least \"ambassador\", the assignee whose issues the ambassador takes",
            file.display()
        );
    };
    noosphere_client::set_harness("beads");
    let dir = file
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let mut conn = Connection::open(&project).await?;
    let resolved = conn.join(&project).await?;
    if !resolved.config.participate {
        bail!("`{}` has not opted in to the mesh", project.participant);
    }
    let on_new = cfg.on_new_work;
    let every = Duration::from_secs(u64::from(cfg.poll_secs.max(5)));
    let f = Factory::new(BeadsQueue::new(cfg, dir.clone()), project, dir, on_new);
    eprintln!(
        "noosphere beads: {} speaks for {} through {}, polling every {}s, new work {}",
        f.project.participant,
        f.queue.cfg.dir.as_deref().unwrap_or(&f.dir).display(),
        f.queue.cfg.ambassador,
        every.as_secs(),
        match on_new {
            noosphere_client::queue::OnNewWork::Hold =>
                format!("held for at most {} minutes", f.queue.cfg.hold_minutes),
            noosphere_client::queue::OnNewWork::Annotate => "annotated".into(),
        }
    );
    tokio::select! {
        r = f.mesh_to_factory(conn) => r,
        r = f.poll(every) => r,
        r = f.backstop() => r,
        () = crate::stopped()? => Ok(()),
    }
}
