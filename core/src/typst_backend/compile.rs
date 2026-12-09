use typst::comemo::{Constraint, Track, Tracked, TrackedMut};
use typst::diag::{bail, SourceResult};
use typst::engine::{Engine, Route, Sink, Traced};
use typst::foundations::{Content, Context, Output, Scopes, StyleChain, Target, TargetElem};
use typst::introspection::{analyze, EmptyIntrospector, Introspector, MAX_ITERS};
use typst::syntax::{ast, Source};
use typst::utils::{LazyHash, Protected};
use typst::{Library, World};
use typst_eval::{Eval, Vm};
use typst_layout::PagedDocument;

pub fn compile(world: &dyn World, main: &Source) -> SourceResult<PagedDocument> {
    let mut sink = Sink::new();
    let traced = Traced::default();
    let document = layout(world.track(), main, traced.track(), &mut sink)?;
    let delayed = sink.delayed();
    if !delayed.is_empty() {
        return Err(delayed);
    }
    Ok(document)
}

fn layout(world: Tracked<dyn World + '_>, main: &Source, traced: Tracked<Traced>, sink: &mut Sink) -> SourceResult<PagedDocument> {
    let library = world.library();
    let base = StyleChain::new(&library.styles);
    let target = TargetElem::target.set(Target::Paged).wrap();
    let styles = base.chain(&target);
    let empty = EmptyIntrospector;

    let content = evaluate(world, library, traced, sink.track_mut(), main)?;

    let mut history: Vec<PagedDocument> = Vec::with_capacity(MAX_ITERS - 1);
    loop {
        let previous = history.last().map(introspector).unwrap_or(&empty);
        let constraint = Constraint::new();
        let mut subsink = Sink::new();
        let mut engine = Engine {
            library,
            world,
            introspector: Protected::new(previous.track_with(&constraint)),
            traced,
            sink: subsink.track_mut(),
            route: Route::default(),
        };

        let document = PagedDocument::create(&mut engine, &content, styles)?;

        if constraint.validate(introspector(&document)) {
            sink.extend_from_sink(subsink);
            return Ok(document);
        }

        if history.len() == MAX_ITERS - 1 {
            let mut introspectors = [&empty as &dyn Introspector; MAX_ITERS + 1];
            for index in 1..MAX_ITERS {
                introspectors[index] = introspector(&history[index - 1]);
            }
            introspectors[MAX_ITERS] = introspector(&document);
            let warnings = analyze(world, introspectors, subsink.introspections());
            sink.extend_from_sink(subsink);
            for warning in warnings {
                sink.warn(warning);
            }
            return Ok(document);
        }

        history.push(document);
    }
}

fn introspector(document: &PagedDocument) -> &dyn Introspector {
    Output::introspector(document)
}

fn evaluate(
    world: Tracked<dyn World + '_>,
    library: &LazyHash<Library>,
    traced: Tracked<Traced>,
    sink: TrackedMut<Sink>,
    source: &Source,
) -> SourceResult<Content> {
    let route = Route::default();
    let introspector = EmptyIntrospector;
    let engine = Engine {
        library,
        world,
        introspector: Protected::new(introspector.track()),
        traced,
        sink,
        route: Route::extend(route.track()).with_id(source.id()),
    };

    let context = Context::none();
    let scopes = Scopes::new(Some(library));
    let root = source.root();
    let mut vm = Vm::new(engine, context.track(), scopes, root.span());

    let (errors, warnings) = root.errors_and_warnings();
    for warning in warnings {
        vm.engine.sink.warn(warning.into());
    }
    if !errors.is_empty() && vm.inspected.is_none() {
        return Err(errors.into_iter().map(Into::into).collect());
    }

    let markup = root.cast::<ast::Markup>().unwrap();
    let output = markup.eval(&mut vm)?;

    if let Some(flow) = vm.flow {
        bail!(flow.forbidden());
    }
    Ok(output)
}
