#pragma once
#include "headless.hpp"
#include "libslic3r/calib.hpp"

namespace Slic3r {
enum class CalibStatus { WAITING, FINISHED };
struct DevCalib {
    CalibStatus m_pa_results_status = CalibStatus::WAITING;
    CalibStatus m_flow_results_status = CalibStatus::WAITING;
    std::vector<PACalibResult> m_pa_calib_results;
    std::vector<FlowRatioCalibResult> m_flow_ratio_results;

    // Inject the legacy auto-calibration profile for this replay.
    bool IsSupportNewAutoCali() const { return false; }
    const DevCalib* GetOwner() const { return this; }
    const DevCalib* GetFilaSystem() const { return this; }
    std::map<int, std::pair<int, int>> GetTrayIndexMap() const { return {}; }

    void ExtrusionCalibGetResultParse(const json&);
    void FlowrateGetResultParse(const json&);
};
}
