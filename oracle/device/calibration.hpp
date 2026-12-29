#pragma once
#include "headless.hpp"
#include "libslic3r/calib.hpp"

namespace Slic3r {
enum class CalibStatus { IDLE, REQUEST, WAITING, FINISHED };
struct DevCalib {
    MachineObject* printer = nullptr;
    CalibStatus m_pa_table_status = CalibStatus::IDLE;
    std::vector<PACalibResult> m_pa_calib_tab;
    CalibStatus GetPAHistoryStatus() const { return m_pa_table_status; }
    void SyncCalibVersion() {} // No calibration version is configured in this replay.
    int RequestPAHistory(const PACalibExtruderInfo&);
    void ResetPAHistory();
    void ExtrusionCalibGetTableParse(const json&);
    int command_get_pa_calibration_tab(const PACalibExtruderInfo& query) const {
        return printer->command_get_pa_calibration_tab(query);
    }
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
