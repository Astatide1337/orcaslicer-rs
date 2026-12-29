// Exercise the pinned 3MF writer with the fields used by DesignerPanel.
#include <fstream>
#include <boost/filesystem.hpp>
#define NANOSVG_IMPLEMENTATION
#include "nanosvg/nanosvg.h"
#include "Model.hpp"
#include "Utils.hpp"
#include "Format/bbs_3mf.hpp"
using namespace Slic3r;
int main(int argc, char **argv) {
    if (argc != 3) return 2;
    set_temporary_dir(getenv("TMPDIR") ? getenv("TMPDIR") : "/tmp");
    Model m;
    DynamicPrintConfig c;
    ConfigSubstitutionContext ctx(ForwardCompatibilitySubstitutionRule::Enable);
    PlateDataPtrs plates;
    std::vector<Preset *> presets;
    Semver ver;
    bool b = false, o = false;
    if (!load_bbs_3mf(argv[1], &c, &ctx, &m, &plates, &presets, &b, &o, &ver, nullptr,
                      LoadStrategy::LoadModel | LoadStrategy::LoadConfig | LoadStrategy::CheckVersion | LoadStrategy::Silence)) return 3;
    if (!m.model_info) m.model_info = std::make_shared<ModelInfo>();
    m.model_info->model_name = "Parts & <tools>";
    m.model_info->description = "First line\nSecond line";
    m.model_info->license = "MIT License";
    m.SetDesigner("A & B", "");
    const std::string folder = m.get_auxiliary_file_temp_path() + "/Bill of Materials";
    boost::filesystem::create_directories(folder);
    std::ofstream(folder + "/parts.csv") << "count,part\n2,pin\n";
    StoreParams s;
    s.path = argv[2];
    s.model = &m;
    s.config = &c;
    if (plates.size() != 1 || m.objects.size() != 1 || m.objects[0]->instances.size() != 1) return 5;
    plates[0]->objects_and_instances.emplace_back(0, 0);
    s.plate_data_list = plates;
    s.project_presets = presets;
    s.strategy = SaveStrategy::SplitModel | SaveStrategy::ShareMesh | SaveStrategy::UseLoadedId;
    bool ok = store_bbs_3mf(s);
    release_PlateData_list(plates);
    for (auto p : presets) delete p;
    return ok ? 0 : 4;
}
