# frozen_string_literal: true

module Outpunch
  module Rails
    class Engine < ::Rails::Engine
      # Outpunch's log events go to Rails.logger unless config.logger says otherwise (false keeps
      # stderr). After initialization, so it sees the app's OutpunchRails.configure.
      config.after_initialize do
        Outpunch.logger = OutpunchRails.logger_for(OutpunchRails.configuration.logger)
      end

      initializer "outpunch_rails.insert_middleware" do |app|
        app.middleware.insert_before 0, Outpunch::Rack::Middleware
      end

      initializer "outpunch_rails.routes" do
        prefix = OutpunchRails.configuration.route_prefix
        ::Rails.application.routes.prepend do
          # format: false keeps a trailing ".pdf" in the path instead of moving it to params[:format]; on the single-segment route it stops "/svc.json" from matching service "svc".
          match "#{prefix}/:service_name/*service_path", to: "outpunch/tunnel#proxy", via: :all, format: false
          # The default keeps a query or body parameter from setting params[:service_path], which the host app may read.
          match "#{prefix}/:service_name",               to: "outpunch/tunnel#proxy", via: :all, format: false,
                                                         defaults: { service_path: "" }
        end
      end
    end
  end
end
