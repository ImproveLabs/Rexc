require 'fileutils'
require 'json'
require 'pathname'
require 'shellwords'

module Rexc
  module Autolinking
    class << self
      attr_accessor :current_resolution
    end

    # Node, or Bun where the app's package.json has "rexc": { "runtime": "bun" }.
    def self.find_node(project_root)
      return ENV['REXC_NODE'] if ENV['REXC_NODE'] && !ENV['REXC_NODE'].empty?
      config = JSON.parse(File.read(File.join(project_root, 'package.json')))['rexc']
      return find_bun if config.is_a?(Hash) && config['runtime'] == 'bun'
      ['/opt/homebrew/bin/node', '/usr/local/bin/node', '/usr/bin/node'].each do |candidate|
        return candidate if File.executable?(candidate)
      end
      'node'
    end

    # A whole path where there is one: Xcode runs the build phase with a PATH of its own.
    def self.find_bun
      dirs = ENV.fetch('PATH', '').split(File::PATH_SEPARATOR) + [File.join(Dir.home, '.bun/bin'), '/opt/homebrew/bin', '/usr/local/bin']
      dirs.map { |dir| File.join(dir, 'bun') }.find { |bun| File.file?(bun) && File.executable?(bun) } || 'bun'
    end

    def self.find_cli
      pkg_root = File.expand_path('..', __dir__)
      pkg_json = JSON.parse(File.read(File.join(pkg_root, 'package.json')))
      bin_rel = (pkg_json['bin'] && pkg_json['bin']['rexc']) || 'bin/rexc.js'
      File.join(pkg_root, bin_rel)
    end

    def self.resolve(project_root)
      node = find_node(project_root)
      cli = find_cli
      output = IO.popen([node, cli, 'autolinking', 'resolve', '--platform', 'apple', '--project', project_root, '--json'], &:read)
      raise "rexc autolinking resolve failed (exit #{$?.exitstatus})" unless $?.success?
      JSON.parse(output)
    end

    def self.find_project_root(podfile_root)
      dir = File.expand_path(podfile_root)
      loop do
        return dir if File.exist?(File.join(dir, 'package.json'))
        parent = File.dirname(dir)
        raise "Rexc autolinking: no package.json above #{podfile_root}" if parent == dir
        dir = parent
      end
    end

    def self.pods_relative(target_path)
      pods_dir = File.join(Pod::Config.instance.project_root, 'Pods')
      rel = Pathname.new(File.realpath(target_path)).relative_path_from(Pathname.new(File.expand_path(pods_dir))).to_s
      "${PODS_ROOT}/#{rel}"
    rescue StandardError
      target_path
    end

    def self.detect_expo(target_definition, project_root)
      return true if target_definition.dependencies.any? { |d| d.name == 'ExpoModulesCore' || d.name.start_with?('ExpoModulesCore/') }
      File.exist?(File.join(project_root, 'node_modules', 'expo-modules-core', 'package.json'))
    end

    def self.write_link_pod(resolution, node_exec)
      project_root = resolution['projectRoot']
      link = resolution['link']
      link_dir = File.join(project_root, '.rexc', 'apple')
      FileUtils.mkdir_p(link_dir)

      header = <<~OBJC
        #import <Foundation/Foundation.h>
        @interface RexcLinkBoot : NSObject
        + (BOOL)start;
        @end
      OBJC
      boot_m = <<~OBJC
        #import "RexcLinkBoot.h"
        #include <stdbool.h>
        extern bool rexc_link_start(void);

        @implementation RexcLinkBoot
        + (void)load {
          if (#{link['autoStart'] ? 'YES' : 'NO'} && ![self start]) {
            [NSException raise:@"RexcLink" format:@"Rust module registration failed"];
          }
        }
        + (BOOL)start {
          return rexc_link_start() ? YES : NO;
        }
        @end
      OBJC
      { 'RexcLinkBoot.h' => header, 'RexcLinkBoot.m' => boot_m }.each do |file, contents|
        path = File.join(link_dir, file)
        File.write(path, contents) unless File.exist?(path) && File.read(path) == contents
      end

      lib_dir_expr = "#{pods_relative(link_dir)}/lib/${PLATFORM_NAME}-${CONFIGURATION}"
      modulemap = resolution['rexc']['apple']['modulemap']
      other_swift_flags = "$(inherited)#{modulemap && File.exist?(modulemap) ? " -Xcc -fmodule-map-file=\"#{pods_relative(modulemap)}\"" : ''}"
      cli = resolution['rexc']['cli']
      library = link['shippedLibrary'] || link['library']
      command = Shellwords.join([node_exec, cli, 'rust', 'build', '--platform', 'apple', '--project', project_root])
      script = <<~SH
        export PATH="$PATH:${CARGO_HOME:-$HOME/.cargo}/bin"
        #{command} --out "${PODS_TARGET_SRCROOT}/lib/${PLATFORM_NAME}-${CONFIGURATION}"
      SH

      podspec = <<~RUBY
        Pod::Spec.new do |s|
          s.name             = 'RexcLink'
          s.version          = '0.1.0'
          s.summary          = 'Linked Rust library for Rexc modules'
          s.license          = 'MIT'
          s.author           = 'Rexc'
          s.homepage         = 'https://github.com/ImproveLabs/Rex'
          s.platforms        = { :ios => '18.0', :osx => '15.0' }
          s.source           = { git: '' }
          s.source_files     = 'RexcLinkBoot.{h,m}'
          s.static_framework = true
          s.pod_target_xcconfig = { 'DEFINES_MODULE' => 'YES' }

          s.script_phase = {
            :name => 'Build Rexc Rust library',
            :script => #{script.inspect},
            :execution_position => :before_compile,
            :always_out_of_date => '1',
          }
          s.user_target_xcconfig = {
            'LIBRARY_SEARCH_PATHS' => "$(inherited) \\"#{lib_dir_expr}\\"",
            'OTHER_LDFLAGS' => "$(inherited) -ObjC -l#{library}",
            'OTHER_SWIFT_FLAGS' => #{other_swift_flags.inspect},
          }
        end
      RUBY
      podspec_path = File.join(link_dir, 'RexcLink.podspec')
      File.write(podspec_path, podspec) unless File.exist?(podspec_path) && File.read(podspec_path) == podspec

      link_dir
    end
  end
end

def use_rexc_modules!(options = {})
  podfile_root = Pod::Config.instance.project_root
  project_root = options[:project_root] || Rexc::Autolinking.find_project_root(podfile_root)
  resolution = Rexc::Autolinking.resolve(project_root)
  use_expo = options.key?(:expo) ? options[:expo] : Rexc::Autolinking.detect_expo(@current_target_definition, project_root)
  Rexc::Autolinking.current_resolution = resolution.merge('expo' => use_expo)
  rexc_core_subspec = use_expo ? 'RexcCore/Expo' : 'RexcCore/Core'

  unless @current_target_definition.dependencies.any? { |d| d.name == 'RexcCore' || d.name.start_with?('RexcCore/') }
    pod rexc_core_subspec, :path => resolution['rexc']['apple']['core']
  end

  resolution['modules'].each do |mod|
    apple = mod['apple']
    next unless apple
    pod_name = apple['pod']
    if @current_target_definition.dependencies.any? { |d| d.name == pod_name || d.name.start_with?("#{pod_name}/") }
      Pod::UI.message "— #{mod['name']} is already added to the target"
      next
    end
    pod pod_name, :path => File.dirname(apple['podspec'])
  end

  link_dir = Rexc::Autolinking.write_link_pod(resolution, Rexc::Autolinking.find_node(resolution['projectRoot']))
  pod 'RexcLink', :path => link_dir unless @current_target_definition.dependencies.any? { |d| d.name == 'RexcLink' }
end

def rexc_module_dependencies(s)
  resolution = Rexc::Autolinking.current_resolution
  # A module pod links the RexcCore variant the app links: with Expo, RexcCore/Expo, whose macros take the Expo
  # arguments (`@RexcModule(views:)`). Depending on RexcCore/Core alone made CocoaPods build a second, Core-only
  # RexcCore for module pods, where those overloads do not exist.
  s.dependency(resolution && resolution['expo'] ? 'RexcCore/Expo' : 'RexcCore/Core')
  return unless resolution
  s.dependency 'ExpoModulesCore' if resolution['expo']

  macros = resolution['rexc']['apple']['macros']
  modulemap = resolution['rexc']['apple']['modulemap']

  flags = ['$(inherited)', '-Xfrontend', '-internalize-at-link']
  if macros && File.exist?(macros)
    macros_expr = Rexc::Autolinking.pods_relative(macros)
    flags << "-load-plugin-executable \"#{macros_expr}#RexcMacros\""
  end
  if modulemap && File.exist?(modulemap)
    modulemap_expr = Rexc::Autolinking.pods_relative(modulemap)
    flags << "-Xcc -fmodule-map-file=\"#{modulemap_expr}\""
  end

  xcconfig = (s.attributes_hash['pod_target_xcconfig'] || {}).dup
  existing_swift = xcconfig['OTHER_SWIFT_FLAGS']
  combined_swift = existing_swift ? "#{existing_swift} #{flags.reject { |f| f == '$(inherited)' }.join(' ')}" : flags.join(' ')
  xcconfig['DEFINES_MODULE'] ||= 'YES'
  xcconfig['SWIFT_COMPILATION_MODE'] ||= 'wholemodule'
  xcconfig['SWIFT_ENFORCE_EXCLUSIVITY[config=Release]'] ||= 'unchecked'
  xcconfig['OTHER_SWIFT_FLAGS'] = combined_swift
  s.pod_target_xcconfig = xcconfig
end
