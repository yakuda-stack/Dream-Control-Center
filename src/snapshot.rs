use crate::board::{self, Board};
use crate::gpu::{self, Gpu};
use crate::hwmon::{self, Sensors};
use crate::root::Root;
use crate::system::{self, CpuTicks, Memory};

pub struct Snapshot {
    pub board: Board,
    pub cpu_name: String,
    pub cpu_load: Option<f32>,
    pub sensors: Sensors,
    pub gpu: Option<Gpu>,
    pub memory: Option<Memory>,
    pub disk_percent: Option<f32>,
}

pub struct Reader {
    root: Root,
    board: Board,
    cpu_name: String,
    ticks: Option<CpuTicks>,
}

impl Reader {
    pub fn new(root: Root) -> Self {
        Self {
            board: board::detect(&root),
            cpu_name: system::cpu_name(&root),
            ticks: system::cpu_ticks(&root),
            root,
        }
    }

    pub fn read(&mut self) -> Snapshot {
        let ticks = system::cpu_ticks(&self.root);
        let cpu_load = system::cpu_load(self.ticks, ticks);
        self.ticks = ticks;
        Snapshot {
            board: self.board.clone(),
            cpu_name: self.cpu_name.clone(),
            cpu_load,
            sensors: hwmon::read(&self.root),
            gpu: gpu::read(&self.root),
            memory: system::memory(&self.root),
            disk_percent: system::disk_used_percent(),
        }
    }
}
