// Port of KiCad 10.0.8 `GetDefaultDescription` of the classes in common/jobs/job_*.cpp.

use super::{Job, RenderFormat, SchNetlistFormat, SchPlotFormat};

impl Job {
    pub fn default_description(&self) -> String {
        let description = match self {
            Job::PcbDrc(_) => "Perform DRC",
            Job::SchErc(_) => "Perform ERC",
            Job::PcbImport(_) => "Import PCB",
            Job::PcbRender(job) => if job.format == RenderFormat::Jpeg { "Render JPEG" } else { "Render PNG" },
            Job::ExportPcb3d(_) => "3D model export",
            Job::ExportPcbGerbers(_) => "Export Gerbers",
            Job::ExportPcbDrill(_) => "Export drill data",
            Job::ExportPcbDxf(_) => "Export DXF",
            Job::ExportPcbPdf(_) => "Export PDF",
            Job::ExportPcbPs(_) => "Export Postscript",
            Job::ExportPcbSvg(_) => "Export SVG",
            Job::ExportPcbHpgl(_) => "Export HPGL",
            Job::ExportPcbGencad(_) => "Export GenCAD File",
            Job::ExportPcbIpc2581(_) => "Export IPC-2581",
            Job::ExportPcbIpcd356(_) => "Export IPC-D-356",
            Job::ExportPcbOdb(_) => "Export ODB++",
            Job::ExportPcbPos(_) => "Export position data",
            Job::ExportPcbStats(_) => "Export board statistics",
            Job::ExportSchPlot(job) => match job.plot.plot_format {
                SchPlotFormat::Pdf => "Export PDF",
                SchPlotFormat::Dxf => "Export DXF",
                SchPlotFormat::Svg => "Export SVG",
                SchPlotFormat::Post => "Export Postscript",
                SchPlotFormat::Hpgl => "Export HPGL",
            },
            Job::ExportSchBom(_) => "Generate bill of materials",
            Job::ExportSchNetlist(job) => match job.format {
                SchNetlistFormat::KicadSexpr => "Export KiCad netlist",
                SchNetlistFormat::KicadXml => "Export XML netlist",
                SchNetlistFormat::OrcadPcb2 => "Export OrcadPCB2 netlist",
                SchNetlistFormat::Allegro => "Export Allegro netlist",
                SchNetlistFormat::Pads => "Export PADS netlist",
                SchNetlistFormat::Cadstar => "Export CadStar netlist",
                SchNetlistFormat::Spice => "Export SPICE netlist",
                SchNetlistFormat::SpiceModel => "Export SPICE Model netlist",
            },
            Job::ExportSchPythonBom(_) => "Schematic PythonBOM export",
            Job::SpecialCopyFiles(_) => "Copy files",
            Job::SpecialExecute(_) => "Execute command",
            Job::Unknown(job) => return format!("Unsupported job type '{}'", job.job_type),
            _ => "",
        };
        description.to_owned()
    }
}
