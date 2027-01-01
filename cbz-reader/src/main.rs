mod library;
mod loader;
mod reader;
mod ui;

use anyhow::{Context, Result, ensure};
use clap::{Parser, ValueEnum};
use opentui::{
    app::{App, AppOptions},
    native::ImageProtocol,
};
use std::{
    io::{self, IsTerminal},
    path::PathBuf,
};

#[derive(Clone, Copy, ValueEnum)]
enum Protocol {
    Auto,
    Kitty,
    Sixel,
    Blocks,
}

impl From<Protocol> for ImageProtocol {
    fn from(p: Protocol) -> Self {
        match p {
            Protocol::Auto => Self::Auto,
            Protocol::Kitty => Self::Kitty,
            Protocol::Sixel => Self::Sixel,
            Protocol::Blocks => Self::Blocks,
        }
    }
}

#[derive(Parser)]
#[command(
    version,
    about = "折页 · 终端漫画阅读器",
    after_help = "V 单/双页   R 阅读方向   T 页目录   ? 帮助   Q 退出"
)]
struct Args {
    /// 漫画 CBZ / ZIP、图片目录或单张图片，省略时浏览当前目录
    path: Option<PathBuf>,
    /// 双页并排显示
    #[arg(short = 'd', long, alias = "double-page")]
    double: bool,
    /// 从右向左阅读，左方向键前进
    #[arg(short = 'r', long)]
    rtl: bool,
    /// 从指定页开始（从 1 计）
    #[arg(short, long)]
    page: Option<std::num::NonZeroUsize>,
    /// 以书架方式打开目录
    #[arg(long)]
    browse: bool,
    /// 禁用阅读进度
    #[arg(long)]
    no_history: bool,
    /// 解码后图片缓存上限（MiB），0 关闭缓存及预加载
    #[arg(long, default_value_t=256,value_parser=clap::value_parser!(u32).range(0..=16384))]
    cache_mib: u32,
    /// 沿阅读方向预加载的页数，反向保留一半，0 关闭预加载
    #[arg(long,default_value_t=4,value_parser=clap::value_parser!(u8).range(0..=32))]
    preload: u8,
    /// 终端图像协议
    #[arg(long, value_enum, default_value = "auto")]
    protocol: Protocol,
}

fn main() -> Result<()> {
    let mut args = Args::parse();
    if let Some(path) = &args.path {
        let path = std::path::absolute(path)?;
        let meta = path
            .metadata()
            .with_context(|| format!("无法访问 {}", path.display()))?;
        ensure!(meta.is_dir() || meta.is_file(), "请选择文件或目录");
        ensure!(!args.browse || meta.is_dir(), "--browse 需要目录");
        args.path = Some(path);
    }
    ensure!(
        io::stdin().is_terminal() && io::stdout().is_terminal(),
        "请在交互式终端中运行"
    );
    let mut options = AppOptions {
        tab_focus: false,
        light_theme: None,
        ..Default::default()
    };
    // Keep both Kitty placements inside one frame even on high-DPI displays.
    // Block output only needs the default queue.
    if !matches!(args.protocol, Protocol::Blocks) {
        options.host.session.max_bytes = 64 * 1024 * 1024;
        options.host.session.span_capacity = 1024;
    }
    let app = App::new(options)?;
    let reader = reader::Reader::attach(&app, args)?;
    let result = app.run();
    reader.borrow().save()?;
    result?;
    Ok(())
}

#[cfg(test)]
mod tests;
