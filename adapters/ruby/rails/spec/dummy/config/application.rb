require "rails"
require "action_controller/railtie"

module Dummy
  class Application < Rails::Application
    # The defaults of the Rails that runs, as a new app on it would have (Gemfile: 7.0;
    # Gemfile.rails8: 8.1)
    config.load_defaults "#{::Rails::VERSION::MAJOR}.#{::Rails::VERSION::MINOR}"
    config.eager_load = false
    config.logger = Logger.new(nil)
    config.autoload_paths << File.expand_path("../app/controllers", __dir__)
  end
end
