"""Run tests declared in a selected Python file, or execute an explicit driver."""
import importlib
import inspect
import json
import pathlib
import sys
import unittest

file = pathlib.Path(sys.argv[1]).resolve()
selection = json.loads(sys.argv[2])
root = file.parent
parts = [file.stem]
while (root / '__init__.py').is_file():
    parts.insert(0, root.name)
    root = root.parent
if parts[-1] == '__init__':
    parts.pop()
sys.path.insert(0, str(root))
module = importlib.import_module('.'.join(parts))
if pathlib.Path(module.__file__).resolve() != file:
    raise RuntimeError(f'Imported a different module: {module.__file__}')

if selection['driver'] is not None:
    exec(compile(selection['driver'], f'{file}:driver', 'exec'), module.__dict__)
    print('Driver completed')
else:
    def cases(suite):
        for item in suite:
            if isinstance(item, unittest.TestSuite):
                yield from cases(item)
            else:
                yield item

    selected = []
    for case in cases(unittest.defaultTestLoader.loadTestsFromModule(module)):
        method = getattr(case, case._testMethodName, None)
        if method is None:
            continue
        method = inspect.unwrap(method)
        location = inspect.getsourcefile(method)
        if location is None or pathlib.Path(location).resolve() != file:
            continue
        names = selection['functions']
        if names is None or method.__qualname__ in names:
            selected.append(case)
    if not selected:
        raise RuntimeError('No unittest cases match the source scope; select a test method or supply a driver')
    names = [case.id() for case in selected]
    if len(sys.argv) > 3 and sys.argv[3] == '--list':
        print('REONIX_TESTS_JSON=' + json.dumps(names))
        sys.exit(0)
    if names != selection['expected']:
        raise RuntimeError('Registered tests changed after discovery')
    result = unittest.TextTestRunner(verbosity=2).run(unittest.TestSuite(selected))
    if not result.wasSuccessful() or result.testsRun == len(result.skipped):
        sys.exit(1)
