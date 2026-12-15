/// R source commands.
#[derive(usage_rs::Args, Debug)]
#[usage(args_override_self = false)]
pub(crate) struct RArgs {
    #[usage(subcommand)]
    pub(crate) command: RCommand,
}

#[derive(usage_rs::Subcommands, Debug)]
pub(crate) enum RCommand {
    /// Resolve the R installation arf would use without starting R.
    Resolve(ResolveArgs),
}

#[derive(usage_rs::Args, Debug)]
#[usage(args_override_self = false)]
pub(crate) struct ResolveArgs {
    #[usage(flatten)]
    pub(crate) r_source: super::shared::RSourceArgs,
}
