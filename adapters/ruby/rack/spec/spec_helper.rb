# frozen_string_literal: true

require "outpunch/rack"
require "nmax/rspec"

# Server events print to stderr by default; keep the spec output to warnings and errors.
Outpunch.log_level = 2

RSpec.configure do |config|
  config.expect_with :rspec do |expectations|
    expectations.include_chain_clauses_in_custom_matcher_descriptions = true
  end
  config.mock_with :rspec do |mocks|
    mocks.verify_partial_doubles = true
  end
  config.shared_context_metadata_behavior = :apply_to_host_groups
end

Dir[File.join(__dir__, "support", "**", "*.rb")].each { |f| require f }
