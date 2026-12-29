# /// script
# [tool.orcaslicer.plugin]
# name = "Test Package"
# version = "1"
# description = "Checks worker state"
# author = "Test"
# ///
from pathlib import Path
import orca
base = Path(__file__).parent
class Echo(orca.script.ScriptPluginCapabilityBase):
    def get_name(self): return 'Echo'
    def on_load(self):
        print('ordinary output')
        self.name = ''
        (base / 'loaded').touch()
    def on_lifecycle_event(self, event, ctx):
        with (base / 'events').open('a') as out:
            print(event.name, file=out)
        if event == orca.ProjectOpened:
            self.name = ctx.name
    def execute(self):
        assert self.save_config('{"foo":1}')
        assert not self.save_config('{')
        assert self.get_config_version() == '1'
        return orca.ExecutionResult.success(self.name)
    def on_unload(self): (base / 'unloaded').touch()
class Mark(orca.slicing.SlicingPipelineCapabilityBase):
    def get_name(self): return 'Mark'
    def execute(self, ctx):
        assert ctx.step == orca.slicing.Step.psGCodePostProcess
        assert ctx.print is None and ctx.object is None and not ctx.cancelled()
        assert ctx.config_value("layer_height") and ctx.config_value("printhost_apikey") is None
        with open(ctx.gcode_path, 'a') as f: f.write('; processed')
        return orca.ExecutionResult.success()
@orca.plugin
class Test(orca.base):
    def register_capabilities(self):
        orca.register_capability(Echo)
        orca.register_capability(Mark)
