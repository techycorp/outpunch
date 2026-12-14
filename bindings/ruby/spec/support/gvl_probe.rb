# frozen_string_literal: true

require "fileutils"
require "rbconfig"
require "tmpdir"

# Compiles spec/support/gvl_probe.c with mkmf, the toolchain Ruby itself builds extensions with
# (as the binding's extconf.rb does), into a temporary directory, once per process, and loads it.
# A missing C compiler or make fails the spec that needs the probe; it is never skipped.
module GvlProbeBuild
  def self.load!
    @load ||= begin
      dir = Dir.mktmpdir("gvl_probe")
      at_exit { FileUtils.rm_rf(dir) }
      FileUtils.cp(File.expand_path("gvl_probe.c", __dir__), dir)
      File.write(File.join(dir, "extconf.rb"), %(require "mkmf"\ncreate_makefile("gvl_probe")\n))
      Dir.chdir(dir) do
        system(RbConfig.ruby, "extconf.rb", out: File::NULL, exception: true)
        system("make", out: File::NULL, exception: true)
      end
      require File.join(dir, "gvl_probe")
      true
    end
  end
end
