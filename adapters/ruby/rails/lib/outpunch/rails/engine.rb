# frozen_string_literal: true

module Outpunch
  module Rails
    class Engine < ::Rails::Engine
      # Outpunch's log events go to Rails.logger unless config.logger says otherwise (false keeps
      # stderr). After initialization, so it sees the app's OutpunchRails.configure.
      config.after_initialize do
        logger = OutpunchRails.configuration.logger
        Outpunch.logger = logger.nil? ? ::Rails.logger : (logger || nil)
      end

      initializer "outpunch_rails.insert_middleware" do |app|
        app.middleware.insert_before 0, Outpunch::Rack::Middleware
      end

      initializer "outpunch_rails.routes" do
        prefix = OutpunchRails.configuration.route_prefix
        ::Rails.application.routes.prepend do
          match "#{prefix}/:service_name/*service_path", to: "outpunch/tunnel#proxy", via: :all
          match "#{prefix}/:service_name",               to: "outpunch/tunnel#proxy", via: :all
        end
      end
    end
  end
end
