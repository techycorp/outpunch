# frozen_string_literal: true

require "outpunch"

RSpec.configure do |config|
  # Specs tagged :real (spec/claims/ruby_builder_claim_spec.rb) need the network and run only on
  # demand: `bundle exec rspec --tag real`.
  config.filter_run_excluding :real unless config.inclusion_filter[:real]
end
